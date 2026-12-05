//! Tira de pestañas: orden visual, pestaña activa y estado de cada pestaña.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::groups::{GroupColor, GroupId, MAX_GROUPS, TabGroup, clean_group_name};
use crate::session::{DEFAULT_CONTEXT, Session, SessionGroup, SessionTab, clip_title};

/// Título que se muestra cuando una pestaña no tiene título ni dirección.
const NEW_TAB_TITLE: &str = "Nueva pestaña";

/// Identificador de pestaña. Nunca se reutiliza dentro de un [`TabStrip`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(u64);

impl TabId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Una pestaña y su estado visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    id: TabId,
    /// Contexto (perfil de WebView2) de la pestaña. No cambia en la vida de la pestaña.
    context: u32,
    url: String,
    title: String,
    loading: bool,
    crashed: bool,
    can_go_back: bool,
    can_go_forward: bool,
    /// Fijada: va en el grupo de la izquierda, angosta y sin X.
    pinned: bool,
    /// Grupo al que pertenece. Una fijada nunca pertenece a un grupo.
    group: Option<GroupId>,
}

impl Tab {
    fn new(id: TabId, context: u32, url: &str, title: &str) -> Self {
        Self {
            id,
            context,
            url: url.to_owned(),
            title: title.to_owned(),
            loading: false,
            crashed: false,
            can_go_back: false,
            can_go_forward: false,
            pinned: false,
            group: None,
        }
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    pub fn context(&self) -> u32 {
        self.context
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Título para mostrar: el título; si está vacío, la dirección; si ambos
    /// están vacíos, "Nueva pestaña". Recortado: una dirección `data:` enorme no llega
    /// entera al dibujo de la pestaña.
    pub fn display_title(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else if !self.url.is_empty() {
            clip_title(&self.url)
        } else {
            NEW_TAB_TITLE
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn is_crashed(&self) -> bool {
        self.crashed
    }

    pub fn can_go_back(&self) -> bool {
        self.can_go_back
    }

    pub fn can_go_forward(&self) -> bool {
        self.can_go_forward
    }

    pub fn is_pinned(&self) -> bool {
        self.pinned
    }

    /// Grupo de la pestaña, si está en uno.
    pub fn group(&self) -> Option<GroupId> {
        self.group
    }
}

/// Dónde se inserta una pestaña nueva.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenPosition {
    End,
    /// Sin pestaña activa equivale a [`OpenPosition::End`].
    AfterActive,
    /// Justo después de la pestaña indicada (o al final si ya no existe). Una pestaña nueva
    /// nunca cae dentro del grupo de las fijadas. Si la pestaña indicada está en un grupo de
    /// pestañas, la nueva entra a ese grupo (también con [`OpenPosition::AfterActive`]).
    AfterTab(TabId),
}

/// Cuántas pestañas cerradas se recuerdan para reabrirlas (Ctrl+Shift+T).
pub const CLOSED_MEMORY: usize = 25;

/// Orden de los cierres del proceso (pestañas de todas las ventanas y ventanas enteras): Ctrl+Shift+T
/// reabre lo último que se cerró, sea una pestaña o una ventana.
static CLOSE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Número de orden para un cierre nuevo: mayor que el de todos los anteriores del proceso.
pub fn next_close_seq() -> u64 {
    CLOSE_SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Pestaña cerrada que se puede reabrir. Solo vive en memoria: la pila no se guarda en disco
/// (propuesta futura: persistirla en la sesión).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub context: u32,
    pub pinned: bool,
    /// Posición que tenía en la franja al cerrarse.
    pub index: usize,
    /// Grupo que tenía. Al reabrir vuelve a él solo si el grupo sigue existiendo.
    pub group: Option<GroupId>,
    /// Nombre y color que tenía su grupo al cerrarse (vacío si no tenía grupo): sirven para
    /// recrearlo con el mismo [`GroupId`] si ya no existe al reabrir.
    pub group_name: String,
    pub group_color: GroupColor,
    /// Orden del cierre ([`next_close_seq`]).
    pub seq: u64,
}

/// Resultado de cerrar una pestaña.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed {
    /// Pestaña que queda activa tras el cierre (`None` si no queda ninguna).
    pub next_active: Option<TabId>,
    /// `true` si se cerró la última pestaña.
    pub was_last: bool,
}

/// Lo que viaja con una pestaña que pasa a otra ventana ([`TabStrip::take_for_move`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedTab {
    pub url: String,
    pub title: String,
    pub context: u32,
}

/// Conjunto ordenado de pestañas con una activa.
#[derive(Debug, Default)]
pub struct TabStrip {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: u64,
    /// Últimas pestañas cerradas, la más reciente al final. Máximo [`CLOSED_MEMORY`].
    closed: Vec<ClosedTab>,
    /// Grupos de pestañas (sin orden propio: el orden visual lo da la posición de sus pestañas).
    groups: Vec<TabGroup>,
    next_group_id: u64,
}

/// Resultado de plegar o desplegar un grupo ([`TabStrip::set_group_collapsed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollapseResult {
    /// El grupo no existe.
    Missing,
    /// No se pudo plegar: la activa está en el grupo y no hay otra pestaña visible a la cual
    /// pasar. El grupo queda como estaba.
    Refused,
    /// Hecho. `activated` es la pestaña que pasó a ser la activa (solo al plegar el grupo
    /// que tenía la activa; el llamador debe mostrar su vista).
    Done { activated: Option<TabId> },
}

impl TabStrip {
    pub fn new() -> Self {
        Self::default()
    }

    /// Franja cuyos identificadores empiezan en `base`. Con varias ventanas, cada franja usa una
    /// base distinta ([`TabStrip::id_base_for_window`]) y un identificador de pestaña es único en
    /// todo el proceso: los mapas de la aplicación pueden usarlo de llave sin saber de qué
    /// ventana es.
    pub fn with_id_base(base: u64) -> Self {
        Self {
            next_id: base,
            ..Self::default()
        }
    }

    /// Base de identificadores de la ventana número `window`: cada ventana tiene 2^32 pestañas
    /// propias, más de lo que se abre en toda una vida.
    pub fn id_base_for_window(window: u32) -> u64 {
        u64::from(window) << 32
    }

    /// Saca la pestaña `id` para llevarla a otra ventana. La franja la cierra sin recordarla
    /// (no entra a "reabrir pestaña cerrada": no se cerró, se movió). Devuelve lo que viaja y el
    /// resultado del cierre (`was_last`: la ventana se quedó sin pestañas).
    ///
    /// Viajan la dirección, el título y el contexto. No viajan el historial de atrás y adelante
    /// (es de la vista, que se vuelve a crear), ni que estuviera fijada o en un grupo (los
    /// grupos son de cada ventana).
    pub fn take_for_move(&mut self, id: TabId) -> Option<(MovedTab, Closed)> {
        let tab = self.get(id)?;
        let moved = MovedTab {
            url: tab.url.clone(),
            title: tab.title.clone(),
            context: tab.context,
        };
        let closed = self.close_inner(id, false)?;
        Some((moved, closed))
    }

    fn allocate_id(&mut self) -> TabId {
        let id = TabId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn insert_tab(
        &mut self,
        url: &str,
        title: &str,
        context: u32,
        position: OpenPosition,
    ) -> TabId {
        let id = self.allocate_id();
        let mut tab = Tab::new(id, context, url, title);
        let after = match position {
            OpenPosition::End => None,
            OpenPosition::AfterActive => self.active.and_then(|active| self.index_of(active)),
            OpenPosition::AfterTab(id) => self.index_of(id),
        };
        let index = after.map_or(self.tabs.len(), |i| i + 1);
        // La nueva entra al grupo de la pestaña que la antecede (abrir "a la derecha" dentro de
        // un grupo, o duplicar). Después de una pestaña sin grupo no puede caer dentro de otro
        // grupo: la siguiente sería, como mucho, el comienzo de ese grupo.
        tab.group = after.and_then(|i| self.tabs[i].group);
        // Una pestaña nueva no se fija sola: nunca cae dentro del grupo de las fijadas.
        let index = index.max(self.pinned_count());
        self.tabs.insert(index.min(self.tabs.len()), tab);
        id
    }

    /// Abre una pestaña en el contexto principal. Los identificadores nunca se reutilizan.
    pub fn open(&mut self, url: &str, position: OpenPosition, activate: bool) -> TabId {
        self.open_in(url, DEFAULT_CONTEXT, position, activate)
    }

    /// Abre una pestaña en el contexto `context`.
    pub fn open_in(
        &mut self,
        url: &str,
        context: u32,
        position: OpenPosition,
        activate: bool,
    ) -> TabId {
        let id = self.insert_tab(url, "", context, position);
        if activate {
            self.set_active(id);
        }
        id
    }

    /// `None` si `id` no existe. Si se cierra la activa queda activa la vecina de
    /// la derecha; si no hay, la de la izquierda. Cerrar una pestaña no activa no
    /// cambia la activa.
    pub fn close(&mut self, id: TabId) -> Option<Closed> {
        self.close_inner(id, false)
    }

    /// Igual que [`TabStrip::close`], pero recuerda la pestaña para [`TabStrip::reopen_closed`]
    /// (si tiene dirección). Quien cierra decide con qué camino: las páginas de error y la de
    /// consentimiento se cierran con `close`, sin recordarlas.
    pub fn close_remembering(&mut self, id: TabId) -> Option<Closed> {
        self.close_inner(id, true)
    }

    fn close_inner(&mut self, id: TabId, remember: bool) -> Option<Closed> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        // Nombre y color del grupo, antes de que un grupo sin pestañas desaparezca.
        let (group_name, group_color) = tab
            .group
            .and_then(|g| self.groups.iter().find(|x| x.id == g))
            .map(|g| (g.name.clone(), g.color))
            .unwrap_or_default();
        // Sin pestañas, un grupo desaparece.
        if let Some(group) = tab.group {
            self.prune_group(group);
        }
        if remember && !tab.url.is_empty() {
            if self.closed.len() == CLOSED_MEMORY {
                self.closed.remove(0);
            }
            self.closed.push(ClosedTab {
                url: tab.url,
                title: tab.title,
                context: tab.context,
                pinned: tab.pinned,
                index,
                group: tab.group,
                group_name,
                group_color,
                seq: next_close_seq(),
            });
        }
        if self.active == Some(id) {
            // La vecina de la derecha, luego la de la izquierda; se prefiere una visible (no
            // dentro de un grupo plegado). Si todas están ocultas, la vecina de siempre.
            let visible = |tab: &&Tab| !self.is_hidden(tab);
            let right = self.tabs.iter().skip(index).find(visible);
            let left = self.tabs.iter().take(index).rev().find(visible);
            let any = self
                .tabs
                .get(index)
                .or_else(|| index.checked_sub(1).and_then(|i| self.tabs.get(i)));
            let next = right.or(left).or(any).map(Tab::id);
            match next {
                Some(next) => self.set_active(next),
                None => self.active = None,
            }
        }
        Some(Closed {
            next_active: self.active,
            was_last: self.tabs.is_empty(),
        })
    }

    /// `false` si `id` no existe.
    pub fn activate(&mut self, id: TabId) -> bool {
        if self.index_of(id).is_some() {
            self.set_active(id);
            true
        } else {
            false
        }
    }

    fn activate_at(&mut self, index: usize) -> Option<TabId> {
        let id = self.tabs.get(index)?.id;
        self.set_active(id);
        Some(id)
    }

    /// Siguiente pestaña, de forma circular. Salta las que están dentro de un grupo plegado
    /// (si todas las demás están ocultas, pasa a la vecina de todos modos y despliega su grupo).
    pub fn activate_next(&mut self) -> Option<TabId> {
        let current = self.active.and_then(|id| self.index_of(id))?;
        let len = self.tabs.len();
        let target = (1..len)
            .map(|step| (current + step) % len)
            .find(|&i| !self.is_hidden(&self.tabs[i]))
            .unwrap_or((current + 1) % len);
        self.activate_at(target)
    }

    /// Pestaña anterior, de forma circular. Igual que [`TabStrip::activate_next`] salta las
    /// ocultas por un grupo plegado.
    pub fn activate_previous(&mut self) -> Option<TabId> {
        let current = self.active.and_then(|id| self.index_of(id))?;
        let len = self.tabs.len();
        let target = (1..len)
            .map(|step| (current + len - step) % len)
            .find(|&i| !self.is_hidden(&self.tabs[i]))
            .unwrap_or((current + len - 1) % len);
        self.activate_at(target)
    }

    /// Índice base 0 sobre todas las pestañas (también las de grupos plegados, que al activarse
    /// despliegan su grupo); `None` si está fuera de rango.
    pub fn activate_index(&mut self, index: usize) -> Option<TabId> {
        self.activate_at(index)
    }

    pub fn activate_last(&mut self) -> Option<TabId> {
        let last = self.tabs.len().checked_sub(1)?;
        self.activate_at(last)
    }

    /// Mueve la pestaña a `index` (índice final, acotado al rango). Conserva la activa y el
    /// estado de todas. Una fijada no sale del grupo de las fijadas ni una sin fijar entra en
    /// él: el índice se acota a su grupo. `false` si `id` no existe.
    ///
    /// Reglas de pertenencia a grupos al soltar (las pestañas de un grupo siguen contiguas):
    /// - Entre dos pestañas del mismo grupo: entra a ese grupo (o sigue en él).
    /// - En el borde de un grupo (a un lado una pestaña del grupo, al otro una que no): la
    ///   pestaña conserva su situación. Si ya era de ese grupo sigue en él; si no, queda fuera,
    ///   pegada al borde. Para sacarla de un grupo arrastrándola hay que llevarla más allá de
    ///   su borde (a una posición que ya no toca al grupo) o usar [`TabStrip::remove_from_group`].
    ///   Es la regla de Chrome, que además mira la distancia del arrastre; el modelo solo
    ///   conoce la posición de destino.
    /// - Si la pestaña es la única de su grupo, el grupo viaja con ella y no se parte otro
    ///   grupo: si el destino cae dentro de otro grupo, pasa a su borde más cercano en la
    ///   dirección del movimiento.
    /// - En cualquier otro lugar la pestaña queda sin grupo.
    pub fn move_tab(&mut self, id: TabId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let mut tab = self.tabs.remove(from);
        let pinned = self.pinned_count();
        if tab.pinned {
            self.tabs.insert(index.min(pinned), tab);
            return true;
        }
        let mut target = index.clamp(pinned, self.tabs.len());
        let own = tab.group;
        let alone = own.is_some_and(|g| !self.tabs.iter().any(|t| t.group == Some(g)));
        tab.group = if alone {
            target = self.snap_slot(target, target >= from);
            own
        } else {
            let prev = target
                .checked_sub(1)
                .and_then(|i| self.tabs.get(i))
                .and_then(|t| t.group);
            let next = self.tabs.get(target).and_then(|t| t.group);
            match (prev, next) {
                (Some(p), Some(n)) if p == n => Some(p),
                _ => own.filter(|&g| prev == Some(g) || next == Some(g)),
            }
        };
        self.tabs.insert(target, tab);
        true
    }

    /// Hay una pestaña cerrada que reabrir.
    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Orden ([`next_close_seq`]) de la pestaña cerrada más reciente, si hay.
    pub fn last_closed_seq(&self) -> Option<u64> {
        self.closed.last().map(|c| c.seq)
    }

    /// Reabre la pestaña cerrada más reciente en su posición (acotada a su grupo, fijadas o no;
    /// al final si ya no cabe) y la activa. `None` si no hay ninguna. El historial de
    /// atrás/adelante no se recupera: la pestaña vuelve con su dirección.
    pub fn reopen_closed(&mut self) -> Option<TabId> {
        let closed = self.closed.pop()?;
        let id = self.allocate_id();
        let mut tab = Tab::new(id, closed.context, &closed.url, &closed.title);
        tab.pinned = closed.pinned;
        let pinned = self.pinned_count();
        let index = if closed.pinned {
            closed.index.min(pinned)
        } else {
            let index = closed.index.clamp(pinned, self.tabs.len());
            // Vuelve a su grupo si sigue existiendo (dentro de los límites del grupo); si no,
            // queda sin grupo y sin partir otro.
            match closed
                .group
                .and_then(|g| self.group_bounds(g).map(|b| (g, b)))
            {
                Some((group, (start, end))) => {
                    tab.group = Some(group);
                    index.clamp(start, end)
                }
                None => {
                    // El grupo ya no existe: se recrea con el mismo id, nombre y color, solo
                    // con esta pestaña, para que las siguientes reabiertas del mismo grupo
                    // entren a él. Sin partir otro grupo y sin llegar al tope de grupos.
                    let slot = self.snap_slot(index, true);
                    if let Some(group) = closed.group
                        && self.groups.len() < MAX_GROUPS
                        && !self.groups.iter().any(|g| g.id == group)
                    {
                        self.groups.push(TabGroup {
                            id: group,
                            name: closed.group_name.clone(),
                            color: closed.group_color,
                            collapsed: false,
                        });
                        self.next_group_id = self.next_group_id.max(group.0 + 1);
                        tab.group = Some(group);
                    }
                    slot
                }
            }
        };
        self.tabs.insert(index, tab);
        self.set_active(id);
        Some(id)
    }

    /// Pestañas que cierra "Cerrar otras pestañas" sobre `id`: todas menos `id` y menos las
    /// fijadas (decisión: las fijadas son las que la persona quiso conservar; cerrarlas por
    /// accidente es lo más caro de deshacer). Vacío si `id` no existe.
    pub fn others_of(&self, id: TabId) -> Vec<TabId> {
        if self.index_of(id).is_none() {
            return Vec::new();
        }
        self.tabs
            .iter()
            .filter(|tab| tab.id != id && !tab.pinned)
            .map(Tab::id)
            .collect()
    }

    /// Pestañas que cierra "Cerrar las pestañas de la derecha" sobre `id`: las que están
    /// después, sin las fijadas (que por construcción van siempre a la izquierda; el filtro
    /// queda por si cambia esa regla). Vacío si `id` no existe.
    pub fn right_of(&self, id: TabId) -> Vec<TabId> {
        let Some(index) = self.index_of(id) else {
            return Vec::new();
        };
        self.tabs[index + 1..]
            .iter()
            .filter(|tab| !tab.pinned)
            .map(Tab::id)
            .collect()
    }

    /// Cuántas pestañas están fijadas. Siempre son las primeras de la tira.
    pub fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|tab| tab.pinned).count()
    }

    /// `false` si `id` no existe o no está fijada.
    pub fn is_pinned(&self, id: TabId) -> bool {
        self.get(id).is_some_and(Tab::is_pinned)
    }

    /// Fija o deja de fijar. Al fijar, la pestaña pasa al final del grupo de fijadas; al dejar
    /// de fijar, al principio de las demás. No cambia la activa. `false` si `id` no existe; si
    /// ya estaba en ese estado no mueve nada.
    pub fn set_pinned(&mut self, id: TabId, pinned: bool) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        if self.tabs[from].pinned == pinned {
            return true;
        }
        let mut tab = self.tabs.remove(from);
        tab.pinned = pinned;
        // Una fijada sale de su grupo de pestañas (y este desaparece si queda vacío).
        let old_group = tab.group.take();
        // Con la pestaña ya fuera de la lista, el grupo de fijadas es el de las demás: el final
        // de ese grupo es también el principio de las que no lo están.
        let at = self.pinned_count();
        self.tabs.insert(at, tab);
        if let Some(group) = old_group {
            self.prune_group(group);
        }
        true
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active
    }

    pub fn active(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// Pestañas en orden visual.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// `false` si `id` no existe.
    pub fn set_url(&mut self, id: TabId, url: &str) -> bool {
        self.get_mut(id)
            .map(|tab| url.clone_into(&mut tab.url))
            .is_some()
    }

    /// `false` si `id` no existe. El título se guarda recortado: una página puede poner un
    /// título de megas y no hace falta copiarlo ni dibujarlo entero.
    pub fn set_title(&mut self, id: TabId, title: &str) -> bool {
        self.get_mut(id)
            .map(|tab| clip_title(title).clone_into(&mut tab.title))
            .is_some()
    }

    /// `false` si `id` no existe.
    pub fn set_loading(&mut self, id: TabId, loading: bool) -> bool {
        self.get_mut(id).map(|tab| tab.loading = loading).is_some()
    }

    /// `false` si `id` no existe.
    pub fn set_crashed(&mut self, id: TabId, crashed: bool) -> bool {
        self.get_mut(id).map(|tab| tab.crashed = crashed).is_some()
    }

    /// `false` si `id` no existe.
    pub fn set_history(&mut self, id: TabId, can_go_back: bool, can_go_forward: bool) -> bool {
        self.get_mut(id)
            .map(|tab| {
                tab.can_go_back = can_go_back;
                tab.can_go_forward = can_go_forward;
            })
            .is_some()
    }

    /// Foto de la sesión: solo pestañas con dirección no vacía; `active` es el
    /// índice dentro de esa lista. Los grupos que se quedan sin pestañas guardadas no se guardan.
    pub fn snapshot(&self) -> Session {
        let mut tabs = Vec::new();
        let mut active = None;
        for tab in self.tabs.iter().filter(|tab| !tab.url.is_empty()) {
            if self.active == Some(tab.id) {
                active = Some(tabs.len());
            }
            tabs.push(SessionTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                context: tab.context,
                pinned: tab.pinned,
                group: tab.group.map(GroupId::get),
            });
        }
        let groups = self
            .groups
            .iter()
            .filter(|g| tabs.iter().any(|t| t.group == Some(g.id.get())))
            .map(|g| SessionGroup {
                id: g.id.get(),
                name: g.name.clone(),
                color: g.color,
                collapsed: g.collapsed,
            })
            .collect();
        Session {
            tabs,
            groups,
            active,
        }
    }

    /// Reconstruye las pestañas de una sesión, con la activa indicada (o la
    /// primera si el índice no sirve). Entrada no confiable: un grupo que no está en la lista
    /// (o repetido, o más allá de [`MAX_GROUPS`]) se ignora, una fijada pierde su grupo, las
    /// pestañas de un mismo grupo se juntan en la posición de la primera y los grupos sin
    /// pestañas se descartan. Si la activa cae en un grupo plegado, el grupo se despliega.
    pub fn from_session(session: &Session) -> Self {
        Self::from_session_with_base(session, 0)
    }

    /// Igual que [`TabStrip::from_session`], con los identificadores desde `base` (ver
    /// [`TabStrip::with_id_base`]).
    pub fn from_session_with_base(session: &Session, base: u64) -> Self {
        let mut strip = Self::with_id_base(base);
        for group in session.groups.iter().take(MAX_GROUPS) {
            if strip.groups.iter().any(|g| g.id.get() == group.id) {
                continue;
            }
            strip.groups.push(TabGroup {
                id: GroupId(group.id),
                name: clean_group_name(&group.name),
                color: group.color,
                collapsed: group.collapsed,
            });
            strip.next_group_id = strip.next_group_id.max(group.id.saturating_add(1));
        }
        for item in &session.tabs {
            let id = strip.insert_tab(&item.url, &item.title, item.context, OpenPosition::End);
            let group = item
                .group
                .filter(|&g| !item.pinned && strip.groups.iter().any(|x| x.id.get() == g))
                .map(GroupId);
            if let Some(tab) = strip.get_mut(id) {
                tab.pinned = item.pinned;
                tab.group = group;
            }
        }
        let index = session
            .active
            .filter(|&i| i < strip.tabs.len())
            .unwrap_or(0);
        let active = strip.tabs.get(index).map(Tab::id);
        // Un archivo editado a mano puede traer fijadas después de otras: las fijadas van
        // primero, con su orden relativo (el orden estable lo conserva).
        strip.tabs.sort_by_key(|tab| !tab.pinned);
        // Y pestañas de un grupo separadas: se juntan en el lugar de la primera.
        let old = std::mem::take(&mut strip.tabs);
        let mut joined: Vec<GroupId> = Vec::new();
        for (i, tab) in old.iter().enumerate() {
            match tab.group {
                None => strip.tabs.push(tab.clone()),
                Some(group) if !joined.contains(&group) => {
                    joined.push(group);
                    strip
                        .tabs
                        .extend(old[i..].iter().filter(|t| t.group == Some(group)).cloned());
                }
                Some(_) => {}
            }
        }
        let tabs = &strip.tabs;
        strip
            .groups
            .retain(|g| tabs.iter().any(|t| t.group == Some(g.id)));
        match active {
            Some(id) => strip.set_active(id),
            None => strip.active = None,
        }
        strip
    }
}

// Grupos de pestañas. Invariantes: las pestañas de un grupo son contiguas, ninguna fijada está
// en un grupo y todo grupo tiene al menos una pestaña.
impl TabStrip {
    /// Grupos existentes (el orden no es el visual; para eso, recorrer [`TabStrip::tabs`]).
    pub fn groups(&self) -> &[TabGroup] {
        &self.groups
    }

    pub fn group(&self, group: GroupId) -> Option<&TabGroup> {
        self.groups.iter().find(|g| g.id == group)
    }

    /// Grupo de la pestaña `id`; `None` si no tiene o no existe.
    pub fn group_of(&self, id: TabId) -> Option<GroupId> {
        self.get(id).and_then(Tab::group)
    }

    /// Pestañas del grupo en orden visual (vacío si el grupo no existe).
    pub fn group_tabs(&self, group: GroupId) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|t| t.group == Some(group))
            .map(Tab::id)
            .collect()
    }

    /// Índices `[inicio, fin)` del grupo en la tira; `None` si no existe.
    pub fn group_range(&self, group: GroupId) -> Option<(usize, usize)> {
        self.group_bounds(group)
    }

    /// `true` si la pestaña no se dibuja porque su grupo está plegado.
    pub fn is_hidden_by_group(&self, id: TabId) -> bool {
        self.get(id).is_some_and(|t| self.is_hidden(t))
    }

    fn is_hidden(&self, tab: &Tab) -> bool {
        tab.group
            .and_then(|g| self.group(g))
            .is_some_and(|g| g.collapsed)
    }

    fn group_bounds(&self, group: GroupId) -> Option<(usize, usize)> {
        let start = self.tabs.iter().position(|t| t.group == Some(group))?;
        let count = self.tabs[start..]
            .iter()
            .take_while(|t| t.group == Some(group))
            .count();
        Some((start, start + count))
    }

    /// Quita el grupo si ya no tiene pestañas.
    fn prune_group(&mut self, group: GroupId) {
        if !self.tabs.iter().any(|t| t.group == Some(group)) {
            self.groups.retain(|g| g.id != group);
        }
    }

    /// Hace activa a `id` y, si estaba en un grupo plegado, lo despliega: una pestaña activa
    /// siempre es visible.
    fn set_active(&mut self, id: TabId) {
        self.active = Some(id);
        if let Some(group) = self.group_of(id)
            && let Some(g) = self.groups.iter_mut().find(|g| g.id == group)
        {
            g.collapsed = false;
        }
    }

    /// Si el hueco `slot` (entre `tabs[slot-1]` y `tabs[slot]`) cae dentro de un grupo, lo
    /// lleva al borde del grupo: el final si `prefer_right`, el principio si no.
    fn snap_slot(&self, slot: usize, prefer_right: bool) -> usize {
        let inside = slot > 0
            && slot < self.tabs.len()
            && self.tabs[slot - 1].group.is_some()
            && self.tabs[slot - 1].group == self.tabs[slot].group;
        if !inside {
            return slot;
        }
        match self.tabs[slot].group.and_then(|g| self.group_bounds(g)) {
            Some((start, end)) => {
                if prefer_right {
                    end
                } else {
                    start
                }
            }
            None => slot,
        }
    }

    /// Crea un grupo con las pestañas indicadas y lo devuelve. Las que no existen, las
    /// fijadas y las repetidas se ignoran; si no queda ninguna (o ya hay [`MAX_GROUPS`]
    /// grupos) devuelve `None`. Las pestañas se juntan, en su orden visual, en la posición
    /// de la primera (si esa posición cae dentro de otro grupo, el grupo nuevo va a su
    /// final: un grupo nunca parte a otro). Las que estaban en otro grupo salen de él. El
    /// grupo nace desplegado y sin cambiar la pestaña activa.
    pub fn create_group(
        &mut self,
        ids: &[TabId],
        name: &str,
        color: GroupColor,
    ) -> Option<GroupId> {
        if self.groups.len() >= MAX_GROUPS {
            return None;
        }
        let selected: Vec<usize> = (0..self.tabs.len())
            .filter(|&i| ids.contains(&self.tabs[i].id) && !self.tabs[i].pinned)
            .collect();
        let first = *selected.first()?;
        let mut moved: Vec<Tab> = selected
            .iter()
            .rev()
            .map(|&i| self.tabs.remove(i))
            .collect();
        moved.reverse();
        let mut old_groups: Vec<GroupId> = moved.iter().filter_map(|t| t.group).collect();
        old_groups.sort_unstable();
        old_groups.dedup();
        // Quitar pestañas no parte a sus grupos viejos; los que quedaron vacíos se descartan.
        for group in old_groups {
            self.prune_group(group);
        }
        // Nada antes de `first` se movió, así que `first` sigue siendo el hueco de la primera.
        let at = self.snap_slot(first, true);
        let id = GroupId(self.next_group_id);
        self.next_group_id = self.next_group_id.saturating_add(1);
        for tab in &mut moved {
            tab.group = Some(id);
        }
        self.tabs.splice(at..at, moved);
        self.groups.push(TabGroup {
            id,
            name: clean_group_name(name),
            color,
            collapsed: false,
        });
        Some(id)
    }

    /// Agrega una pestaña a un grupo existente: queda al final del grupo (si ya era del grupo,
    /// pasa a su final). Sale de su grupo anterior. `false` si la pestaña o el grupo no existen
    /// o la pestaña está fijada. No cambia la activa; si el grupo está plegado y la pestaña
    /// era la activa, el grupo se despliega (una activa siempre es visible).
    pub fn add_to_group(&mut self, id: TabId, group: GroupId) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        if self.tabs[from].pinned || self.group(group).is_none() {
            return false;
        }
        let mut tab = self.tabs.remove(from);
        let old = tab.group.replace(group);
        let at = match self.group_bounds(group) {
            Some((_, end)) => end,
            // Era el único miembro: el grupo no se mueve.
            None => from,
        };
        self.tabs.insert(at, tab);
        if let Some(old) = old.filter(|&g| g != group) {
            self.prune_group(old);
        }
        if self.active == Some(id) {
            self.set_active(id);
        }
        true
    }

    /// Saca una pestaña de su grupo: queda justo después del grupo. `false` si no existe o no
    /// está en un grupo. Si era la única del grupo, el grupo desaparece y no se mueve nada.
    pub fn remove_from_group(&mut self, id: TabId) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let Some(group) = self.tabs[from].group else {
            return false;
        };
        let mut tab = self.tabs.remove(from);
        tab.group = None;
        let at = self.group_bounds(group).map_or(from, |(_, end)| end);
        self.tabs.insert(at, tab);
        self.prune_group(group);
        true
    }

    /// Cambia el nombre (se limpia y se recorta a 64 caracteres; vacío quita el nombre).
    /// `false` si el grupo no existe.
    pub fn rename_group(&mut self, group: GroupId, name: &str) -> bool {
        self.groups
            .iter_mut()
            .find(|g| g.id == group)
            .map(|g| g.name = clean_group_name(name))
            .is_some()
    }

    /// `false` si el grupo no existe.
    pub fn set_group_color(&mut self, group: GroupId, color: GroupColor) -> bool {
        self.groups
            .iter_mut()
            .find(|g| g.id == group)
            .map(|g| g.color = color)
            .is_some()
    }

    /// Pliega o despliega un grupo. Como Chrome, el grupo que contiene la pestaña activa no se
    /// pliega sin activar otra: se activa la primera pestaña visible a la derecha del grupo;
    /// si no hay, la primera visible a su izquierda; si no hay ninguna (todo lo demás está
    /// oculto o no existe), se rechaza ([`CollapseResult::Refused`]) y el grupo no cambia.
    /// Desplegar nunca cambia la activa. Plegar un grupo ya plegado (o desplegar uno ya
    /// desplegado) no cambia nada.
    pub fn set_group_collapsed(&mut self, group: GroupId, collapsed: bool) -> CollapseResult {
        let Some((start, end)) = self.group_bounds(group) else {
            return CollapseResult::Missing;
        };
        let mut activated = None;
        if collapsed && self.active.is_some_and(|a| self.group_of(a) == Some(group)) {
            let visible = |t: &&Tab| !self.is_hidden(t);
            let right = self.tabs.iter().skip(end).find(visible);
            let left = self.tabs.iter().take(start).rev().find(visible);
            let Some(next) = right.or(left).map(Tab::id) else {
                return CollapseResult::Refused;
            };
            self.set_active(next);
            activated = Some(next);
        }
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group) {
            g.collapsed = collapsed;
        }
        CollapseResult::Done { activated }
    }

    /// Mueve el grupo entero. `to` es el hueco de destino contado sobre las demás pestañas
    /// (sin las del grupo): 0 es el principio. Se acota a no pasar sobre las fijadas ni al
    /// final, y si cae dentro de otro grupo pasa a su borde más cercano en la dirección del
    /// movimiento. `false` si el grupo no existe.
    pub fn move_group(&mut self, group: GroupId, to: usize) -> bool {
        let Some((start, end)) = self.group_bounds(group) else {
            return false;
        };
        let block: Vec<Tab> = self.tabs.drain(start..end).collect();
        let pinned = self.pinned_count();
        let slot = to.clamp(pinned, self.tabs.len());
        let slot = self.snap_slot(slot, slot >= start);
        self.tabs.splice(slot..slot, block);
        true
    }

    /// Pestañas que hay que cerrar para "Cerrar grupo", en orden visual. No cambia nada: el
    /// llamador las cierra una a una con [`TabStrip::close_remembering`] y el grupo desaparece
    /// al cerrarse la última. Vacío si el grupo no existe.
    pub fn ids_to_close_group(&self, group: GroupId) -> Vec<TabId> {
        self.group_tabs(group)
    }

    /// Desagrupa: las pestañas se quedan donde están y el grupo desaparece. `false` si no existe.
    pub fn ungroup(&mut self, group: GroupId) -> bool {
        if self.group(group).is_none() {
            return false;
        }
        for tab in self.tabs.iter_mut().filter(|t| t.group == Some(group)) {
            tab.group = None;
        }
        self.groups.retain(|g| g.id != group);
        true
    }

    /// Duplica una pestaña: la copia (misma dirección, título y contexto, sin fijar y sin
    /// historial) va justo a su derecha y entra al mismo grupo. `None` si `id` no existe.
    pub fn duplicate(&mut self, id: TabId, activate: bool) -> Option<TabId> {
        let source = self.get(id)?;
        let (url, title, context) = (source.url.clone(), source.title.clone(), source.context);
        let copy = self.insert_tab(&url, &title, context, OpenPosition::AfterTab(id));
        if activate {
            self.set_active(copy);
        }
        Some(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_with(n: usize) -> (TabStrip, Vec<TabId>) {
        let mut strip = TabStrip::new();
        let ids = (0..n)
            .map(|i| strip.open(&format!("https://e.com/{i}"), OpenPosition::End, false))
            .collect();
        (strip, ids)
    }

    #[test]
    fn open_after_a_given_tab() {
        let (mut strip, ids) = strip_with(3);
        let n = strip.open("n", OpenPosition::AfterTab(ids[0]), true);
        assert_eq!(order(&strip), vec![ids[0], n, ids[1], ids[2]]);
        assert_eq!(strip.active_id(), Some(n));
        // Tras una fijada cae después de todas las fijadas.
        strip.set_pinned(ids[2], true);
        let m = strip.open("m", OpenPosition::AfterTab(ids[2]), false);
        assert_eq!(strip.index_of(m), Some(1));
        // Pestaña inexistente: al final.
        let z = strip.open("z", OpenPosition::AfterTab(TabId(999)), false);
        assert_eq!(strip.index_of(z), Some(strip.len() - 1));
    }

    #[test]
    fn others_and_right_skip_pinned() {
        let (mut strip, ids) = strip_with(5);
        strip.set_pinned(ids[3], true); // orden: 3, 0, 1, 2, 4
        assert_eq!(strip.others_of(ids[1]), vec![ids[0], ids[2], ids[4]]);
        assert_eq!(strip.right_of(ids[1]), vec![ids[2], ids[4]]);
        assert_eq!(strip.right_of(ids[4]), Vec::<TabId>::new());
        assert_eq!(strip.right_of(ids[3]), vec![ids[0], ids[1], ids[2], ids[4]]);
        assert!(strip.others_of(TabId(999)).is_empty());
        assert!(strip.right_of(TabId(999)).is_empty());
    }

    #[test]
    fn reopen_closed_restores_position_and_activates() {
        let (mut strip, ids) = strip_with(4);
        assert!(!strip.can_reopen());
        strip.close_remembering(ids[1]);
        strip.close_remembering(ids[2]);
        assert!(strip.can_reopen());
        let first = strip.reopen_closed().unwrap();
        assert_eq!(strip.get(first).map(Tab::url), Some("https://e.com/2"));
        assert_eq!(strip.index_of(first), Some(1));
        assert_eq!(strip.active_id(), Some(first));
        let second = strip.reopen_closed().unwrap();
        assert_eq!(strip.index_of(second), Some(1));
        assert!(strip.reopen_closed().is_none());
        assert!(!strip.can_reopen());
    }

    #[test]
    fn reopen_closed_clamps_and_keeps_pinned() {
        let (mut strip, ids) = strip_with(3);
        strip.set_pinned(ids[0], true);
        strip.close_remembering(ids[0]);
        strip.close_remembering(ids[2]); // índice 1, al final
        strip.close(ids[1]); // `close` a secas no recuerda
        let tab = strip.open("x", OpenPosition::End, false);
        let back = strip.reopen_closed().unwrap();
        // Cabe como máximo en la posición 1 (solo hay una pestaña).
        assert_eq!(strip.index_of(back), Some(1));
        assert_eq!(strip.index_of(tab), Some(0));
        let pinned = strip.reopen_closed().unwrap();
        assert!(strip.is_pinned(pinned));
        assert_eq!(strip.index_of(pinned), Some(0));
        assert!(strip.reopen_closed().is_none());
    }

    #[test]
    fn closes_are_ordered_across_strips() {
        let mut a = TabStrip::new();
        let mut b = TabStrip::new();
        let x = a.open("https://a.example/", OpenPosition::End, true);
        let y = b.open("https://b.example/", OpenPosition::End, true);
        assert_eq!(a.last_closed_seq(), None);
        a.close_remembering(x);
        b.close_remembering(y);
        let (first, second) = (a.last_closed_seq().unwrap(), b.last_closed_seq().unwrap());
        assert!(second > first);
        assert!(next_close_seq() > second);
        a.reopen_closed();
        assert_eq!(a.last_closed_seq(), None);
    }

    #[test]
    fn closed_memory_is_bounded_and_skips_empty_urls() {
        let mut strip = TabStrip::new();
        let keep = strip.open("keep", OpenPosition::End, true);
        for i in 0..(CLOSED_MEMORY + 5) {
            let id = strip.open(&format!("https://e.com/{i}"), OpenPosition::End, false);
            strip.close_remembering(id);
        }
        let blank = strip.open("", OpenPosition::End, false);
        strip.close_remembering(blank);
        let mut count = 0;
        let mut last = None;
        while let Some(id) = strip.reopen_closed() {
            count += 1;
            last = strip.get(id).map(|t| t.url().to_owned());
        }
        assert_eq!(count, CLOSED_MEMORY);
        assert_eq!(last.as_deref(), Some("https://e.com/5"));
        assert!(strip.get(keep).is_some());
    }

    fn order(strip: &TabStrip) -> Vec<TabId> {
        strip.tabs().iter().map(Tab::id).collect()
    }

    #[test]
    fn open_at_end_and_activate() {
        let mut strip = TabStrip::new();
        let a = strip.open("a", OpenPosition::End, true);
        let b = strip.open("b", OpenPosition::End, true);
        assert_eq!(order(&strip), vec![a, b]);
        assert_eq!(strip.active_id(), Some(b));
        assert_eq!(strip.active().map(Tab::url), Some("b"));
    }

    #[test]
    fn open_after_active() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[0]);
        let n = strip.open("n", OpenPosition::AfterActive, false);
        assert_eq!(order(&strip), vec![ids[0], n, ids[1], ids[2]]);
    }

    #[test]
    fn open_after_active_without_active_goes_to_end() {
        let (mut strip, ids) = strip_with(2);
        let n = strip.open("n", OpenPosition::AfterActive, false);
        assert_eq!(order(&strip), vec![ids[0], ids[1], n]);
    }

    #[test]
    fn open_without_activate_keeps_active() {
        let mut strip = TabStrip::new();
        let a = strip.open("a", OpenPosition::End, true);
        strip.open("b", OpenPosition::End, false);
        assert_eq!(strip.active_id(), Some(a));
        let mut other = TabStrip::new();
        other.open("a", OpenPosition::End, false);
        assert_eq!(other.active_id(), None);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut strip = TabStrip::new();
        let a = strip.open("a", OpenPosition::End, true);
        strip.close(a);
        let b = strip.open("b", OpenPosition::End, true);
        assert_ne!(a, b);
        assert_ne!(a.get(), b.get());
    }

    #[test]
    fn close_active_in_middle_picks_right() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[1]);
        let closed = strip.close(ids[1]);
        assert_eq!(
            closed,
            Some(Closed {
                next_active: Some(ids[2]),
                was_last: false
            })
        );
        assert_eq!(strip.active_id(), Some(ids[2]));
    }

    #[test]
    fn close_active_rightmost_picks_left() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[2]);
        let closed = strip.close(ids[2]);
        assert_eq!(closed.and_then(|c| c.next_active), Some(ids[1]));
        assert_eq!(strip.active_id(), Some(ids[1]));
    }

    #[test]
    fn close_only_tab() {
        let mut strip = TabStrip::new();
        let a = strip.open("a", OpenPosition::End, true);
        assert_eq!(
            strip.close(a),
            Some(Closed {
                next_active: None,
                was_last: true
            })
        );
        assert!(strip.is_empty());
        assert_eq!(strip.active_id(), None);
    }

    #[test]
    fn close_inactive_keeps_active() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[2]);
        let closed = strip.close(ids[0]);
        assert_eq!(
            closed,
            Some(Closed {
                next_active: Some(ids[2]),
                was_last: false
            })
        );
        assert_eq!(strip.active_id(), Some(ids[2]));
        assert_eq!(strip.len(), 2);
    }

    #[test]
    fn close_missing_id() {
        let (mut strip, ids) = strip_with(1);
        strip.close(ids[0]);
        assert_eq!(strip.close(ids[0]), None);
    }

    #[test]
    fn next_and_previous_are_circular() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[2]);
        assert_eq!(strip.activate_next(), Some(ids[0]));
        assert_eq!(strip.activate_previous(), Some(ids[2]));
        assert_eq!(strip.activate_previous(), Some(ids[1]));
    }

    #[test]
    fn next_and_previous_with_one_or_zero_tabs() {
        let mut strip = TabStrip::new();
        assert_eq!(strip.activate_next(), None);
        assert_eq!(strip.activate_previous(), None);
        let a = strip.open("a", OpenPosition::End, true);
        assert_eq!(strip.activate_next(), Some(a));
        assert_eq!(strip.activate_previous(), Some(a));
    }

    #[test]
    fn activate_index_and_last() {
        let (mut strip, ids) = strip_with(3);
        assert_eq!(strip.activate_index(1), Some(ids[1]));
        assert_eq!(strip.active_id(), Some(ids[1]));
        assert_eq!(strip.activate_index(3), None);
        assert_eq!(strip.active_id(), Some(ids[1]));
        assert_eq!(strip.activate_last(), Some(ids[2]));
        assert_eq!(TabStrip::new().activate_last(), None);
    }

    #[test]
    fn activate_by_id() {
        let (mut strip, ids) = strip_with(2);
        assert!(strip.activate(ids[1]));
        strip.close(ids[0]);
        assert!(!strip.activate(ids[0]));
    }

    #[test]
    fn move_forward_backward_and_clamped() {
        let (mut strip, ids) = strip_with(4);
        strip.activate(ids[1]);
        assert!(strip.move_tab(ids[0], 2));
        assert_eq!(order(&strip), vec![ids[1], ids[2], ids[0], ids[3]]);
        assert!(strip.move_tab(ids[3], 0));
        assert_eq!(order(&strip), vec![ids[3], ids[1], ids[2], ids[0]]);
        assert!(strip.move_tab(ids[3], 99));
        assert_eq!(order(&strip), vec![ids[1], ids[2], ids[0], ids[3]]);
        assert_eq!(strip.active_id(), Some(ids[1]));
    }

    #[test]
    fn move_to_same_position_changes_nothing() {
        let (mut strip, ids) = strip_with(3);
        assert!(strip.move_tab(ids[1], 1));
        assert_eq!(order(&strip), ids);
    }

    #[test]
    fn move_to_start_and_end() {
        let (mut strip, ids) = strip_with(3);
        assert!(strip.move_tab(ids[2], 0));
        assert_eq!(order(&strip), vec![ids[2], ids[0], ids[1]]);
        assert!(strip.move_tab(ids[2], 2));
        assert_eq!(order(&strip), ids);
    }

    #[test]
    fn move_keeps_active_and_state() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[0]);
        strip.set_title(ids[0], "Titulo");
        assert!(strip.move_tab(ids[0], 2));
        assert_eq!(strip.active_id(), Some(ids[0]));
        assert_eq!(strip.index_of(ids[0]), Some(2));
        assert_eq!(strip.get(ids[0]).map(Tab::title), Some("Titulo"));
    }

    #[test]
    fn move_missing_id() {
        let (mut strip, ids) = strip_with(2);
        strip.close(ids[0]);
        assert!(!strip.move_tab(ids[0], 0));
    }

    #[test]
    fn setters_update_state() {
        let (mut strip, ids) = strip_with(1);
        let id = ids[0];
        assert!(strip.set_url(id, "https://nueva.example/"));
        assert!(strip.set_title(id, "Hola"));
        assert!(strip.set_loading(id, true));
        assert!(strip.set_crashed(id, true));
        assert!(strip.set_history(id, true, true));
        let tab = strip.get(id).expect("existe");
        assert_eq!(tab.url(), "https://nueva.example/");
        assert_eq!(tab.title(), "Hola");
        assert!(tab.is_loading() && tab.is_crashed());
        assert!(tab.can_go_back() && tab.can_go_forward());
    }

    #[test]
    fn setters_with_missing_id_return_false() {
        let (mut strip, ids) = strip_with(1);
        strip.close(ids[0]);
        let id = ids[0];
        assert!(!strip.set_url(id, "x"));
        assert!(!strip.set_title(id, "x"));
        assert!(!strip.set_loading(id, true));
        assert!(!strip.set_crashed(id, true));
        assert!(!strip.set_history(id, true, true));
        assert!(strip.get(id).is_none());
        assert_eq!(strip.index_of(id), None);
    }

    #[test]
    fn display_title_three_cases() {
        let mut strip = TabStrip::new();
        let id = strip.open("", OpenPosition::End, true);
        assert_eq!(strip.get(id).map(Tab::display_title), Some("Nueva pestaña"));
        strip.set_url(id, "https://a.example/");
        assert_eq!(
            strip.get(id).map(Tab::display_title),
            Some("https://a.example/")
        );
        strip.set_title(id, "Título");
        assert_eq!(strip.get(id).map(Tab::display_title), Some("Título"));
    }

    #[test]
    fn snapshot_skips_empty_urls_and_adjusts_active() {
        let mut strip = TabStrip::new();
        strip.open("", OpenPosition::End, false);
        let b = strip.open("https://b/", OpenPosition::End, false);
        let c = strip.open("https://c/", OpenPosition::End, true);
        strip.set_title(b, "B");
        let snap = strip.snapshot();
        assert_eq!(snap.tabs.len(), 2);
        assert_eq!(snap.tabs[0].title, "B");
        assert_eq!(snap.active, Some(1));
        let empty = strip.open("", OpenPosition::End, true);
        assert_eq!(strip.snapshot().active, None);
        assert_ne!(empty, c);
    }

    #[test]
    fn from_session_valid_invalid_and_empty() {
        let tab = |u: &str| SessionTab {
            group: None,
            url: u.to_owned(),
            title: String::new(),
            context: DEFAULT_CONTEXT,
            pinned: false,
        };
        let mut session = Session {
            groups: Vec::new(),
            tabs: vec![tab("a"), tab("b"), tab("c")],
            active: Some(2),
        };
        session.tabs[1].context = 3;
        let strip = TabStrip::from_session(&session);
        assert_eq!(strip.len(), 3);
        assert_eq!(strip.active().map(Tab::url), Some("c"));
        let contexts: Vec<u32> = strip.tabs().iter().map(Tab::context).collect();
        assert_eq!(contexts, [1, 3, 1]);
        assert_eq!(strip.snapshot(), session);

        session.active = Some(9);
        let strip = TabStrip::from_session(&session);
        assert_eq!(strip.active().map(Tab::url), Some("a"));

        session.active = None;
        let strip = TabStrip::from_session(&session);
        assert_eq!(strip.active().map(Tab::url), Some("a"));

        let strip = TabStrip::from_session(&Session::default());
        assert!(strip.is_empty());
        assert_eq!(strip.active_id(), None);
    }

    #[test]
    fn pin_moves_to_end_of_pinned_group_and_unpin_to_start_of_the_rest() {
        let (mut strip, ids) = strip_with(5);
        assert_eq!(strip.pinned_count(), 0);
        assert!(strip.set_pinned(ids[3], true));
        assert_eq!(order(&strip), vec![ids[3], ids[0], ids[1], ids[2], ids[4]]);
        assert!(strip.set_pinned(ids[1], true));
        assert_eq!(order(&strip), vec![ids[3], ids[1], ids[0], ids[2], ids[4]]);
        assert_eq!(strip.pinned_count(), 2);
        assert!(strip.is_pinned(ids[3]) && strip.is_pinned(ids[1]));
        assert!(!strip.is_pinned(ids[0]));
        // Fijar de nuevo no mueve nada.
        assert!(strip.set_pinned(ids[3], true));
        assert_eq!(order(&strip), vec![ids[3], ids[1], ids[0], ids[2], ids[4]]);
        // Dejar de fijar: al principio de las sin fijar.
        assert!(strip.set_pinned(ids[3], false));
        assert_eq!(order(&strip), vec![ids[1], ids[3], ids[0], ids[2], ids[4]]);
        assert_eq!(strip.pinned_count(), 1);
        assert!(!strip.set_pinned(TabId(999), true));
        assert!(!strip.is_pinned(TabId(999)));
    }

    #[test]
    fn pinning_does_not_change_the_active_tab() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[2]);
        strip.set_pinned(ids[2], true);
        assert_eq!(strip.active_id(), Some(ids[2]));
        strip.set_pinned(ids[0], true);
        assert_eq!(strip.active_id(), Some(ids[2]));
    }

    #[test]
    fn new_tabs_never_land_inside_the_pinned_group() {
        let (mut strip, ids) = strip_with(3);
        strip.set_pinned(ids[0], true);
        strip.set_pinned(ids[1], true);
        strip.activate(ids[0]);
        let n = strip.open("n", OpenPosition::AfterActive, false);
        assert_eq!(order(&strip), vec![ids[0], ids[1], n, ids[2]]);
        assert!(!strip.is_pinned(n));
        assert_eq!(strip.pinned_count(), 2);
    }

    #[test]
    fn move_to_stays_inside_its_group() {
        let (mut strip, ids) = strip_with(5);
        strip.set_pinned(ids[0], true);
        strip.set_pinned(ids[1], true);
        // Una sin fijar no entra al grupo de fijadas.
        strip.move_tab(ids[4], 0);
        assert_eq!(order(&strip), vec![ids[0], ids[1], ids[4], ids[2], ids[3]]);
        // Una fijada no sale del suyo.
        strip.move_tab(ids[0], 4);
        assert_eq!(order(&strip), vec![ids[1], ids[0], ids[4], ids[2], ids[3]]);
    }

    #[test]
    fn closing_a_pinned_tab_works_and_updates_the_count() {
        let (mut strip, ids) = strip_with(3);
        strip.set_pinned(ids[1], true);
        assert!(strip.close(ids[1]).is_some());
        assert_eq!(strip.pinned_count(), 0);
        assert_eq!(strip.len(), 2);
    }

    #[test]
    fn pinned_survive_the_session_round_trip_in_order() {
        let (mut strip, ids) = strip_with(4);
        strip.set_pinned(ids[2], true);
        strip.set_pinned(ids[0], true);
        strip.activate(ids[3]);
        let snap = strip.snapshot();
        let flags: Vec<bool> = snap.tabs.iter().map(|t| t.pinned).collect();
        assert_eq!(flags, [true, true, false, false]);
        let text = snap.to_text();
        let back = TabStrip::from_session(&Session::from_text(&text).expect("válida"));
        let urls: Vec<&str> = back.tabs().iter().map(Tab::url).collect();
        assert_eq!(
            urls,
            [
                "https://e.com/2",
                "https://e.com/0",
                "https://e.com/1",
                "https://e.com/3"
            ]
        );
        assert_eq!(back.pinned_count(), 2);
        assert_eq!(back.active().map(Tab::url), Some("https://e.com/3"));
    }

    #[test]
    fn from_session_puts_pinned_first_even_if_the_file_says_otherwise() {
        let tab = |u: &str, pinned: bool| SessionTab {
            group: None,
            url: u.to_owned(),
            title: String::new(),
            context: DEFAULT_CONTEXT,
            pinned,
        };
        let session = Session {
            groups: Vec::new(),
            tabs: vec![
                tab("a", false),
                tab("b", true),
                tab("c", false),
                tab("d", true),
            ],
            active: Some(2),
        };
        let strip = TabStrip::from_session(&session);
        let urls: Vec<&str> = strip.tabs().iter().map(Tab::url).collect();
        assert_eq!(urls, ["b", "d", "a", "c"]);
        assert_eq!(strip.pinned_count(), 2);
        assert_eq!(strip.active().map(Tab::url), Some("c"));
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    fn strip_with(n: usize) -> (TabStrip, Vec<TabId>) {
        let mut strip = TabStrip::new();
        let ids = (0..n)
            .map(|i| strip.open(&format!("https://e.com/{i}"), OpenPosition::End, false))
            .collect();
        (strip, ids)
    }

    fn order(strip: &TabStrip) -> Vec<TabId> {
        strip.tabs().iter().map(Tab::id).collect()
    }

    /// Contigüidad, fijadas fuera de grupos y grupos sin pestañas vacíos.
    fn check(strip: &TabStrip) {
        for group in strip.groups() {
            let (start, end) = strip.group_range(group.id()).expect("grupo con pestañas");
            let members = strip.group_tabs(group.id()).len();
            assert_eq!(end - start, members, "grupo partido");
        }
        for tab in strip.tabs() {
            if let Some(g) = tab.group() {
                assert!(strip.group(g).is_some(), "pestaña con grupo inexistente");
                assert!(!tab.is_pinned(), "fijada en un grupo");
            }
        }
        let mut ids: Vec<_> = strip.groups().iter().map(TabGroup::id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), strip.groups().len());
    }

    fn group_of(strip: &mut TabStrip, ids: &[TabId]) -> GroupId {
        strip
            .create_group(ids, "g", GroupColor::Coral)
            .expect("grupo")
    }

    #[test]
    fn create_gathers_tabs_at_the_first_position() {
        let (mut strip, ids) = strip_with(5);
        strip.activate(ids[4]);
        let g = strip
            .create_group(&[ids[3], ids[1]], "  Trabajo ", GroupColor::Turquesa)
            .expect("grupo");
        assert_eq!(order(&strip), vec![ids[0], ids[1], ids[3], ids[2], ids[4]]);
        assert_eq!(strip.group_range(g), Some((1, 3)));
        assert_eq!(strip.group(g).map(TabGroup::name), Some("Trabajo"));
        assert_eq!(
            strip.group(g).map(TabGroup::color),
            Some(GroupColor::Turquesa)
        );
        assert_eq!(strip.group_of(ids[3]), Some(g));
        assert_eq!(strip.group_of(ids[0]), None);
        assert_eq!(strip.active_id(), Some(ids[4]));
        assert!(!strip.group(g).unwrap().is_collapsed());
        check(&strip);
    }

    #[test]
    fn create_ignores_missing_pinned_and_duplicates() {
        let (mut strip, ids) = strip_with(3);
        strip.set_pinned(ids[0], true);
        assert_eq!(strip.create_group(&[], "", GroupColor::Rosa), None);
        assert_eq!(strip.create_group(&[ids[0]], "", GroupColor::Rosa), None);
        assert_eq!(
            strip.create_group(&[TabId(999)], "", GroupColor::Rosa),
            None
        );
        let g = strip
            .create_group(&[ids[2], ids[2], ids[0], TabId(999)], "", GroupColor::Rosa)
            .expect("grupo");
        assert_eq!(strip.group_tabs(g), vec![ids[2]]);
        assert_eq!(strip.group(g).map(TabGroup::name), Some(""));
        check(&strip);
    }

    #[test]
    fn create_never_splits_another_group() {
        let (mut strip, ids) = strip_with(5);
        let old = group_of(&mut strip, &[ids[1], ids[2], ids[3]]);
        let new = group_of(&mut strip, &[ids[2]]);
        assert_eq!(order(&strip), vec![ids[0], ids[1], ids[3], ids[2], ids[4]]);
        assert_eq!(strip.group_tabs(old), vec![ids[1], ids[3]]);
        assert_eq!(strip.group_tabs(new), vec![ids[2]]);
        // Tomar todas las pestañas de un grupo lo deja vacío y desaparece.
        let again = group_of(&mut strip, &[ids[1], ids[3]]);
        assert!(strip.group(old).is_none());
        assert_eq!(strip.group_tabs(again), vec![ids[1], ids[3]]);
        check(&strip);
    }

    #[test]
    fn group_ids_are_never_reused_and_limit_applies() {
        let (mut strip, ids) = strip_with(1);
        let a = group_of(&mut strip, &[ids[0]]);
        strip.ungroup(a);
        let b = group_of(&mut strip, &[ids[0]]);
        assert_ne!(a, b);
        let mut many = TabStrip::new();
        let tabs: Vec<TabId> = (0..=MAX_GROUPS)
            .map(|i| many.open(&format!("u{i}"), OpenPosition::End, false))
            .collect();
        for tab in tabs.iter().take(MAX_GROUPS) {
            assert!(many.create_group(&[*tab], "", GroupColor::Verde).is_some());
        }
        assert_eq!(
            many.create_group(&[tabs[MAX_GROUPS]], "", GroupColor::Verde),
            None
        );
        check(&many);
    }

    #[test]
    fn add_goes_to_the_end_of_the_group() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        assert!(strip.add_to_group(ids[0], g));
        assert_eq!(order(&strip), vec![ids[1], ids[2], ids[0], ids[3], ids[4]]);
        assert!(strip.add_to_group(ids[4], g));
        assert_eq!(order(&strip), vec![ids[1], ids[2], ids[0], ids[4], ids[3]]);
        // Ya del grupo: pasa al final.
        assert!(strip.add_to_group(ids[1], g));
        assert_eq!(strip.group_tabs(g), vec![ids[2], ids[0], ids[4], ids[1]]);
        assert!(!strip.add_to_group(TabId(999), g));
        assert!(!strip.add_to_group(ids[3], GroupId(999)));
        strip.set_pinned(ids[3], true);
        assert!(!strip.add_to_group(ids[3], g));
        check(&strip);
    }

    #[test]
    fn add_moves_between_groups_and_drops_the_empty_one() {
        let (mut strip, ids) = strip_with(4);
        let a = group_of(&mut strip, &[ids[0]]);
        let b = group_of(&mut strip, &[ids[2], ids[3]]);
        assert!(strip.add_to_group(ids[0], b));
        assert!(strip.group(a).is_none());
        assert_eq!(strip.group_tabs(b), vec![ids[2], ids[3], ids[0]]);
        check(&strip);
    }

    #[test]
    fn remove_leaves_the_tab_right_after_the_group() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2], ids[3]]);
        assert!(strip.remove_from_group(ids[1]));
        assert_eq!(order(&strip), vec![ids[0], ids[2], ids[3], ids[1], ids[4]]);
        assert_eq!(strip.group_of(ids[1]), None);
        assert_eq!(strip.group_tabs(g), vec![ids[2], ids[3]]);
        assert!(!strip.remove_from_group(ids[1]));
        assert!(!strip.remove_from_group(TabId(999)));
        // La última del grupo: el grupo desaparece y esa pestaña no se mueve.
        strip.remove_from_group(ids[2]);
        let before = order(&strip);
        assert!(strip.remove_from_group(ids[3]));
        assert!(strip.group(g).is_none());
        assert_eq!(order(&strip), before);
        check(&strip);
    }

    #[test]
    fn rename_and_recolor() {
        let (mut strip, ids) = strip_with(1);
        let g = group_of(&mut strip, &[ids[0]]);
        assert!(strip.rename_group(g, &"x".repeat(200)));
        assert_eq!(strip.group(g).unwrap().name().chars().count(), 64);
        assert!(strip.rename_group(g, "  "));
        assert_eq!(strip.group(g).unwrap().name(), "");
        assert!(strip.set_group_color(g, GroupColor::Grafito));
        assert_eq!(strip.group(g).unwrap().color(), GroupColor::Grafito);
        assert!(!strip.rename_group(GroupId(999), "a"));
        assert!(!strip.set_group_color(GroupId(999), GroupColor::Rosa));
    }

    #[test]
    fn collapsing_a_group_without_the_active_tab_just_hides_it() {
        let (mut strip, ids) = strip_with(4);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.activate(ids[0]);
        assert_eq!(
            strip.set_group_collapsed(g, true),
            CollapseResult::Done { activated: None }
        );
        assert!(strip.is_hidden_by_group(ids[1]));
        assert!(!strip.is_hidden_by_group(ids[0]));
        assert_eq!(strip.active_id(), Some(ids[0]));
        assert_eq!(
            strip.set_group_collapsed(g, false),
            CollapseResult::Done { activated: None }
        );
        assert!(!strip.is_hidden_by_group(ids[1]));
        assert_eq!(
            strip.set_group_collapsed(GroupId(999), true),
            CollapseResult::Missing
        );
    }

    #[test]
    fn collapsing_the_group_of_the_active_tab_activates_another() {
        let (mut strip, ids) = strip_with(4);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.activate(ids[1]);
        // Primero la visible de la derecha del grupo.
        assert_eq!(
            strip.set_group_collapsed(g, true),
            CollapseResult::Done {
                activated: Some(ids[3])
            }
        );
        assert_eq!(strip.active_id(), Some(ids[3]));
        // Sin nada a la derecha, la de la izquierda.
        let (mut strip, ids) = strip_with(3);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.activate(ids[2]);
        assert_eq!(
            strip.set_group_collapsed(g, true),
            CollapseResult::Done {
                activated: Some(ids[0])
            }
        );
        check(&strip);
    }

    #[test]
    fn collapsing_is_refused_when_nothing_else_is_visible() {
        let (mut strip, ids) = strip_with(2);
        let g = group_of(&mut strip, &[ids[0], ids[1]]);
        strip.activate(ids[0]);
        assert_eq!(strip.set_group_collapsed(g, true), CollapseResult::Refused);
        assert!(!strip.group(g).unwrap().is_collapsed());
        assert_eq!(strip.active_id(), Some(ids[0]));
        // Las que están en otro grupo plegado tampoco cuentan como visibles.
        let (mut strip, ids) = strip_with(4);
        let a = group_of(&mut strip, &[ids[0], ids[1]]);
        let b = group_of(&mut strip, &[ids[2], ids[3]]);
        strip.activate(ids[2]);
        assert!(matches!(
            strip.set_group_collapsed(a, true),
            CollapseResult::Done { .. }
        ));
        assert_eq!(strip.set_group_collapsed(b, true), CollapseResult::Refused);
    }

    #[test]
    fn activating_a_hidden_tab_unfolds_its_group() {
        let (mut strip, ids) = strip_with(3);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.activate(ids[0]);
        strip.set_group_collapsed(g, true);
        assert!(strip.activate(ids[2]));
        assert!(!strip.group(g).unwrap().is_collapsed());
        strip.activate(ids[0]);
        strip.set_group_collapsed(g, true);
        strip.activate_index(1);
        assert!(!strip.group(g).unwrap().is_collapsed());
    }

    #[test]
    fn next_and_previous_skip_hidden_tabs_and_close_prefers_visible() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.activate(ids[0]);
        strip.set_group_collapsed(g, true);
        assert_eq!(strip.activate_next(), Some(ids[3]));
        assert_eq!(strip.activate_previous(), Some(ids[0]));
        assert_eq!(strip.activate_previous(), Some(ids[4]));
        // Cerrar la activa elige una vecina visible, no una oculta.
        strip.activate(ids[3]);
        strip.close(ids[3]);
        assert_eq!(strip.active_id(), Some(ids[4]));
        strip.close(ids[4]);
        assert_eq!(strip.active_id(), Some(ids[0]));
        assert!(strip.group(g).unwrap().is_collapsed());
        check(&strip);
    }

    #[test]
    fn closing_the_last_tab_of_a_group_removes_the_group() {
        let (mut strip, ids) = strip_with(3);
        let g = group_of(&mut strip, &[ids[0], ids[1]]);
        strip.close(ids[0]);
        assert!(strip.group(g).is_some());
        strip.close(ids[1]);
        assert!(strip.group(g).is_none());
        assert!(strip.groups().is_empty());
        check(&strip);
    }

    #[test]
    fn move_group_moves_the_block_and_respects_other_groups_and_pinned() {
        let (mut strip, ids) = strip_with(6);
        strip.set_pinned(ids[5], true); // 5 0 1 2 3 4
        let a = group_of(&mut strip, &[ids[0], ids[1]]);
        let b = group_of(&mut strip, &[ids[3], ids[4]]);
        // Hacia la derecha, al final.
        assert!(strip.move_group(a, 99));
        assert_eq!(
            order(&strip),
            vec![ids[5], ids[2], ids[3], ids[4], ids[0], ids[1]]
        );
        // Al principio: no pasa sobre la fijada.
        assert!(strip.move_group(a, 0));
        assert_eq!(
            order(&strip),
            vec![ids[5], ids[0], ids[1], ids[2], ids[3], ids[4]]
        );
        // Destino dentro de otro grupo: pasa a su borde en la dirección del movimiento.
        assert!(strip.move_group(a, 3)); // entre ids[3] e ids[4], dentro de b
        assert_eq!(strip.group_range(b), Some((2, 4)));
        assert_eq!(strip.group_range(a), Some((4, 6)));
        assert!(!strip.move_group(GroupId(999), 0));
        check(&strip);
    }

    #[test]
    fn close_list_and_ungroup() {
        let (mut strip, ids) = strip_with(4);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        assert_eq!(strip.ids_to_close_group(g), vec![ids[1], ids[2]]);
        assert!(strip.ids_to_close_group(GroupId(999)).is_empty());
        for id in strip.ids_to_close_group(g) {
            strip.close_remembering(id);
        }
        assert!(strip.group(g).is_none());
        let (mut strip, ids) = strip_with(3);
        let g = group_of(&mut strip, &[ids[0], ids[1]]);
        let before = order(&strip);
        assert!(strip.ungroup(g));
        assert_eq!(order(&strip), before);
        assert!(strip.groups().is_empty());
        assert!(strip.tabs().iter().all(|t| t.group().is_none()));
        assert!(!strip.ungroup(g));
    }

    #[test]
    fn dropping_between_two_tabs_of_a_group_joins_it() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2], ids[3]]);
        // Índice final 2: queda entre ids[1] e ids[2].
        assert!(strip.move_tab(ids[4], 2));
        assert_eq!(strip.group_of(ids[4]), Some(g));
        assert_eq!(strip.group_tabs(g), vec![ids[1], ids[4], ids[2], ids[3]]);
        check(&strip);
        // Una pestaña de otro grupo (con más miembros) también entra y deja el suyo.
        let (mut strip, ids) = strip_with(6);
        let g = group_of(&mut strip, &[ids[1], ids[2], ids[3]]);
        let h = group_of(&mut strip, &[ids[0], ids[5]]);
        assert!(strip.move_tab(ids[0], 3));
        assert_eq!(strip.group_of(ids[0]), Some(g));
        assert_eq!(strip.group_tabs(h), vec![ids[5]]);
        check(&strip);
    }

    #[test]
    fn dropping_at_a_group_edge_keeps_the_tab_outside() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        // Justo después del grupo (índice final 3) y justo antes (índice final 0 -> 1).
        assert!(strip.move_tab(ids[0], 2));
        assert_eq!(strip.group_of(ids[0]), None);
        assert_eq!(strip.group_range(g), Some((0, 2)));
        assert!(strip.move_tab(ids[4], 0));
        assert_eq!(strip.group_of(ids[4]), None);
        assert_eq!(strip.group_range(g), Some((1, 3)));
        check(&strip);
    }

    #[test]
    fn a_member_dropped_at_its_own_edge_stays_and_past_the_edge_leaves() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        // Al final del grupo (su propio borde): sigue siendo miembro.
        assert!(strip.move_tab(ids[1], 2));
        assert_eq!(strip.group_of(ids[1]), Some(g));
        assert_eq!(strip.group_tabs(g), vec![ids[2], ids[1]]);
        // Más allá del borde (ya no toca al grupo): sale.
        assert!(strip.move_tab(ids[1], 4));
        assert_eq!(strip.group_of(ids[1]), None);
        assert_eq!(strip.group_tabs(g), vec![ids[2]]);
        check(&strip);
    }

    #[test]
    fn a_lone_member_carries_its_group_and_never_splits_another() {
        let (mut strip, ids) = strip_with(5);
        let a = group_of(&mut strip, &[ids[0]]);
        let b = group_of(&mut strip, &[ids[2], ids[3]]);
        // Hacia la derecha, al interior de b: pasa a su final.
        assert!(strip.move_tab(ids[0], 2));
        assert_eq!(strip.group_of(ids[0]), Some(a));
        assert_eq!(strip.group_range(b), Some((1, 3)));
        assert_eq!(strip.group_range(a), Some((3, 4)));
        // Hacia la izquierda, al interior de b: pasa a su principio.
        assert!(strip.move_tab(ids[0], 2));
        assert_eq!(strip.group_range(a), Some((1, 2)));
        assert_eq!(strip.group_range(b), Some((2, 4)));
        check(&strip);
    }

    #[test]
    fn pinned_never_join_groups_by_dragging() {
        let (mut strip, ids) = strip_with(4);
        strip.set_pinned(ids[0], true);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        assert!(strip.move_tab(ids[0], 2));
        assert_eq!(strip.group_of(ids[0]), None);
        assert_eq!(strip.index_of(ids[0]), Some(0));
        assert_eq!(strip.group_tabs(g), vec![ids[1], ids[2]]);
        // Una sin fijar no entra al grupo de fijadas ni queda en el hueco.
        assert!(strip.move_tab(ids[3], 0));
        assert_eq!(strip.group_of(ids[3]), None);
        check(&strip);
    }

    #[test]
    fn pinning_a_grouped_tab_takes_it_out() {
        let (mut strip, ids) = strip_with(3);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        assert!(strip.set_pinned(ids[1], true));
        assert_eq!(strip.group_of(ids[1]), None);
        assert_eq!(strip.group_tabs(g), vec![ids[2]]);
        assert_eq!(strip.index_of(ids[1]), Some(0));
        assert!(strip.set_pinned(ids[2], true));
        assert!(strip.group(g).is_none());
        check(&strip);
    }

    #[test]
    fn duplicate_joins_the_same_group() {
        let (mut strip, ids) = strip_with(4);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.set_title(ids[1], "Título");
        let copy = strip.duplicate(ids[1], true).expect("copia");
        assert_eq!(strip.group_of(copy), Some(g));
        assert_eq!(order(&strip)[..4], [ids[0], ids[1], copy, ids[2]]);
        assert_eq!(strip.get(copy).map(Tab::url), Some("https://e.com/1"));
        assert_eq!(strip.get(copy).map(Tab::title), Some("Título"));
        assert_eq!(strip.active_id(), Some(copy));
        // Duplicar una sin grupo no crea grupo.
        let plain = strip.duplicate(ids[0], false).expect("copia");
        assert_eq!(strip.group_of(plain), None);
        assert!(strip.duplicate(TabId(999), false).is_none());
        check(&strip);
    }

    #[test]
    fn opening_to_the_right_inside_a_group_joins_it() {
        let (mut strip, ids) = strip_with(4);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        let mid = strip.open("m", OpenPosition::AfterTab(ids[1]), false);
        let last = strip.open("z", OpenPosition::AfterTab(ids[2]), false);
        assert_eq!(strip.group_tabs(g), vec![ids[1], mid, ids[2], last]);
        strip.activate(ids[1]);
        let after = strip.open("n", OpenPosition::AfterActive, false);
        assert_eq!(strip.group_of(after), Some(g));
        // Después de una sin grupo, con el grupo a continuación: queda fuera.
        let out = strip.open("o", OpenPosition::AfterTab(ids[0]), false);
        assert_eq!(strip.group_of(out), None);
        // Al final de la tira: sin grupo.
        let end = strip.open("e", OpenPosition::End, false);
        assert_eq!(strip.group_of(end), None);
        check(&strip);
    }

    #[test]
    fn reopen_returns_to_its_group_while_it_exists() {
        let (mut strip, ids) = strip_with(5);
        let g = group_of(&mut strip, &[ids[1], ids[2], ids[3]]);
        strip.close_remembering(ids[2]);
        let back = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.group_of(back), Some(g));
        assert_eq!(strip.index_of(back), Some(2));
        assert_eq!(strip.group_tabs(g).len(), 3);
        // Cerrada la última pestaña del grupo, el grupo desaparece; al reabrir se recrea con el
        // mismo id, nombre y color, y las siguientes reabiertas del grupo entran a él.
        strip.close_remembering(ids[1]);
        strip.close_remembering(back);
        strip.close_remembering(ids[3]);
        assert!(strip.group(g).is_none());
        let again = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.group_of(again), Some(g));
        let next = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.group_of(next), Some(g));
        assert_eq!(strip.group_tabs(g).len(), 2);
        check(&strip);
    }

    #[test]
    fn reopen_recreates_group_with_same_name_and_color() {
        let (mut strip, ids) = strip_with(4);
        let g = strip
            .create_group(&[ids[1]], "Trabajo", GroupColor::Verde)
            .expect("grupo");
        strip.close_remembering(ids[1]);
        assert!(strip.group(g).is_none());
        let back = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.group_of(back), Some(g));
        let group = strip.group(g).expect("recreado");
        assert_eq!(group.name(), "Trabajo");
        assert_eq!(group.color(), GroupColor::Verde);
        // Un grupo nuevo no reutiliza el id.
        let other = strip
            .create_group(&[ids[0]], "", GroupColor::Rosa)
            .expect("grupo");
        assert_ne!(other, g);
        check(&strip);
    }

    #[test]
    fn reopen_pinned_never_recreates_a_group() {
        let (mut strip, ids) = strip_with(3);
        strip.set_pinned(ids[0], true);
        strip.close_remembering(ids[0]);
        let back = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.group_of(back), None);
        assert!(strip.groups().is_empty());
    }

    #[test]
    fn reopen_outside_a_group_never_lands_inside_another() {
        let (mut strip, ids) = strip_with(5);
        strip.close_remembering(ids[2]); // índice 2
        let g = group_of(&mut strip, &[ids[1], ids[3]]);
        let back = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.group_of(back), None);
        assert_eq!(strip.group_range(g), Some((1, 3)));
        assert_eq!(strip.index_of(back), Some(3));
        check(&strip);
    }

    #[test]
    fn reopening_into_a_collapsed_group_unfolds_it() {
        let (mut strip, ids) = strip_with(4);
        let g = group_of(&mut strip, &[ids[1], ids[2]]);
        strip.close_remembering(ids[2]);
        strip.activate(ids[0]);
        strip.set_group_collapsed(g, true);
        let back = strip.reopen_closed().expect("reabierta");
        assert_eq!(strip.active_id(), Some(back));
        assert!(!strip.group(g).unwrap().is_collapsed());
    }

    #[test]
    fn session_round_trip_keeps_groups() {
        let (mut strip, ids) = strip_with(6);
        strip.set_pinned(ids[5], true);
        let a = strip
            .create_group(&[ids[0], ids[1]], "Trabajo", GroupColor::Turquesa)
            .expect("grupo");
        let b = strip
            .create_group(&[ids[3]], "", GroupColor::Violeta)
            .expect("grupo");
        strip.activate(ids[4]);
        strip.set_group_collapsed(b, true);
        let text = strip.snapshot().to_text();
        let back = TabStrip::from_session(&Session::from_text(&text).expect("válida"));
        assert_eq!(back.groups().len(), 2);
        let urls = |s: &TabStrip| {
            s.tabs()
                .iter()
                .map(|t| t.url().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(urls(&back), urls(&strip));
        let ga = back.tabs().iter().find_map(Tab::group).expect("grupo");
        assert_eq!(ga.get(), a.get());
        assert_eq!(back.group(ga).map(TabGroup::name), Some("Trabajo"));
        let gb = GroupId(b.get());
        assert_eq!(back.group(gb).map(TabGroup::is_collapsed), Some(true));
        assert_eq!(
            back.group(gb).map(TabGroup::color),
            Some(GroupColor::Violeta)
        );
        assert_eq!(back.active().map(Tab::url), Some("https://e.com/4"));
        // Los ids nuevos no chocan con los guardados.
        let mut back = back;
        let fresh = back.tabs()[4].id();
        let g = back
            .create_group(&[fresh], "", GroupColor::Verde)
            .expect("grupo");
        assert!(g.get() > b.get() && g.get() > a.get());
        check(&back);
    }

    #[test]
    fn snapshot_skips_groups_whose_tabs_have_no_address() {
        let mut strip = TabStrip::new();
        let blank = strip.open("", OpenPosition::End, false);
        let real = strip.open("https://a/", OpenPosition::End, false);
        strip.create_group(&[blank], "vacío", GroupColor::Rosa);
        strip.create_group(&[real], "real", GroupColor::Verde);
        let snap = strip.snapshot();
        assert_eq!(snap.groups.len(), 1);
        assert_eq!(snap.groups[0].name, "real");
    }

    #[test]
    fn from_session_heals_a_hostile_file() {
        let tab = |u: &str, group: Option<u64>, pinned: bool| SessionTab {
            url: u.to_owned(),
            title: String::new(),
            context: DEFAULT_CONTEXT,
            pinned,
            group,
        };
        let group = |id: u64, collapsed: bool| SessionGroup {
            id,
            name: "n".repeat(500),
            color: GroupColor::Coral,
            collapsed,
        };
        let session = Session {
            // Grupo 1 partido, grupo 2 sin pestañas, grupo 1 repetido, pestaña con grupo 9
            // inexistente y una fijada dentro de un grupo.
            tabs: vec![
                tab("a", Some(1), false),
                tab("b", None, false),
                tab("c", Some(1), false),
                tab("d", Some(9), false),
                tab("e", Some(1), true),
            ],
            groups: vec![group(1, true), group(2, false), group(1, false)],
            active: Some(2),
        };
        let strip = TabStrip::from_session(&session);
        let urls: Vec<&str> = strip.tabs().iter().map(Tab::url).collect();
        assert_eq!(urls, ["e", "a", "c", "b", "d"]);
        assert_eq!(strip.groups().len(), 1);
        let g = &strip.groups()[0];
        assert_eq!(g.name().chars().count(), 64);
        // La activa estaba en el grupo plegado: se despliega.
        assert!(!g.is_collapsed());
        assert_eq!(strip.active().map(Tab::url), Some("c"));
        check(&strip);
    }

    #[test]
    fn from_session_caps_the_number_of_groups() {
        let session = Session {
            tabs: (0..MAX_GROUPS + 5)
                .map(|i| SessionTab {
                    url: format!("u{i}"),
                    title: String::new(),
                    context: DEFAULT_CONTEXT,
                    pinned: false,
                    group: Some(i as u64),
                })
                .collect(),
            groups: (0..MAX_GROUPS + 5)
                .map(|i| SessionGroup {
                    id: i as u64,
                    name: String::new(),
                    color: GroupColor::Verde,
                    collapsed: false,
                })
                .collect(),
            active: None,
        };
        let strip = TabStrip::from_session(&session);
        assert_eq!(strip.groups().len(), MAX_GROUPS);
        assert_eq!(strip.len(), MAX_GROUPS + 5);
        check(&strip);
    }

    // ---- Varias ventanas ---------------------------------------------------------------------

    #[test]
    fn ids_of_two_windows_never_collide() {
        let mut first = TabStrip::with_id_base(TabStrip::id_base_for_window(0));
        let mut second = TabStrip::with_id_base(TabStrip::id_base_for_window(1));
        let a = first.open("https://a/", OpenPosition::End, true);
        let b = second.open("https://b/", OpenPosition::End, true);
        assert_ne!(a, b);
        assert_eq!(b.get() >> 32, 1);
        // Los ids no se reutilizan ni al cerrar.
        first.close(a);
        assert_ne!(first.open("https://c/", OpenPosition::End, true), a);
        // Una sesión restaurada también usa la base de su ventana.
        let session = Session {
            tabs: vec![SessionTab {
                url: "https://s/".to_owned(),
                title: String::new(),
                context: DEFAULT_CONTEXT,
                pinned: false,
                group: None,
            }],
            groups: Vec::new(),
            active: Some(0),
        };
        let restored = TabStrip::from_session_with_base(&session, TabStrip::id_base_for_window(5));
        assert_eq!(restored.tabs()[0].id().get() >> 32, 5);
    }

    #[test]
    fn taking_a_tab_for_another_window_moves_url_title_and_context_only() {
        let mut strip = TabStrip::new();
        let first = strip.open_in("https://a/", 4, OpenPosition::End, true);
        let second = strip.open("https://b/", OpenPosition::End, true);
        strip.set_title(first, "Titulo A");
        strip.set_pinned(first, true);
        strip.set_history(first, true, true);
        let (moved, closed) = strip.take_for_move(first).expect("existe");
        assert_eq!(
            moved,
            MovedTab {
                url: "https://a/".to_owned(),
                title: "Titulo A".to_owned(),
                context: 4,
            }
        );
        // Queda la otra, activa; no se cerró la ventana.
        assert_eq!(strip.len(), 1);
        assert!(!closed.was_last);
        assert_eq!(closed.next_active, Some(second));
        // No se movió a "reabrir pestaña cerrada".
        assert!(!strip.can_reopen());
    }

    #[test]
    fn taking_the_only_tab_reports_that_the_window_is_empty() {
        let mut strip = TabStrip::new();
        let only = strip.open("https://a/", OpenPosition::End, true);
        let (_, closed) = strip.take_for_move(only).expect("existe");
        assert!(closed.was_last);
        assert_eq!(closed.next_active, None);
        assert!(strip.is_empty());
        assert!(strip.take_for_move(only).is_none());
    }

    #[test]
    fn a_tab_leaving_a_group_prunes_an_emptied_group() {
        let mut strip = TabStrip::new();
        let a = strip.open("https://a/", OpenPosition::End, true);
        let _b = strip.open("https://b/", OpenPosition::End, true);
        strip
            .create_group(&[a], "G", GroupColor::Verde)
            .expect("grupo");
        assert_eq!(strip.groups().len(), 1);
        strip.take_for_move(a).expect("existe");
        assert!(strip.groups().is_empty());
        check(&strip);
    }
}

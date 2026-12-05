//! Grupos de pestañas: lo que la interfaz pide desde la etiqueta de un grupo y desde el menú de
//! una pestaña, aplicado al modelo ([`tn_tabs::TabStrip`]).
//!
//! El modelo decide las reglas (contigüidad, fijadas fuera de los grupos, plegado de la activa);
//! aquí solo se llama a sus operaciones, se marca la sesión como pendiente de guardar y se
//! repinta la franja. Cerrar un grupo cierra cada pestaña por el camino normal
//! ([`App::close_tab`]): sesión, memoria, vistas y pila de cerradas incluidas. Nada de esto
//! escribe nombres de grupo en el registro.

use std::sync::OnceLock;

use tn_shell::{GroupColorInfo, GroupItem};
use tn_tabs::{CollapseResult, GroupColor, GroupId, OpenPosition, TabGroup, TabStrip};

use super::App;

/// Paleta de grupos para la interfaz, en el orden de [`GroupColor::ALL`].
pub(super) fn palette() -> &'static [GroupColorInfo] {
    static PALETTE: OnceLock<Vec<GroupColorInfo>> = OnceLock::new();
    PALETTE.get_or_init(|| {
        GroupColor::ALL
            .iter()
            .map(|c| GroupColorInfo {
                name: c.name().to_owned(),
                rgb: c.rgb(),
                rgb_night: c.rgb_night(),
                dark_text: c.prefers_dark_text(),
            })
            .collect()
    })
}

/// Posición de `color` en la paleta de la interfaz.
fn color_index(color: GroupColor) -> usize {
    GroupColor::ALL
        .iter()
        .position(|c| *c == color)
        .unwrap_or(0)
}

/// Los grupos de la tira, tal como los muestra la interfaz.
pub(super) fn items(strip: &TabStrip) -> Vec<GroupItem> {
    strip
        .groups()
        .iter()
        .map(|g| GroupItem {
            id: g.id().get(),
            name: g.name().to_owned(),
            count: strip
                .tabs()
                .iter()
                .filter(|t| t.group() == Some(g.id()))
                .count(),
            color: color_index(g.color()),
            collapsed: g.is_collapsed(),
        })
        .collect()
}

/// Color de un grupo nuevo: el primero de la paleta que ningún grupo usa; con todos usados,
/// sigue el turno según cuántos grupos hay.
pub(super) fn next_color(used: &[GroupColor]) -> GroupColor {
    GroupColor::ALL
        .iter()
        .copied()
        .find(|c| !used.contains(c))
        .unwrap_or(GroupColor::ALL[used.len() % GroupColor::ALL.len()])
}

impl App {
    fn find_group(&self, raw: u64) -> Option<GroupId> {
        self.strip
            .groups()
            .iter()
            .map(TabGroup::id)
            .find(|g| g.get() == raw)
    }

    /// El modelo cambió: se guarda la sesión y se repinta la franja.
    fn groups_changed(&mut self) {
        self.session_dirty = true;
        self.refresh_tabs();
    }

    /// Clic en la etiqueta: plegar o desplegar. Si el grupo no se puede plegar (tiene la activa
    /// y no hay otra pestaña visible a la cual pasar) no pasa nada.
    pub(super) fn group_toggle(&mut self, raw: u64) {
        let Some(group) = self.find_group(raw) else {
            return;
        };
        let Some(collapsed) = self.strip.group(group).map(TabGroup::is_collapsed) else {
            return;
        };
        let before = self.strip.active_id();
        match self.strip.set_group_collapsed(group, !collapsed) {
            CollapseResult::Done { activated } => {
                if activated.is_some() {
                    // Plegar el grupo de la activa pasó a otra pestaña: se muestra su vista.
                    self.sync_active(before);
                }
                self.groups_changed();
            }
            CollapseResult::Refused | CollapseResult::Missing => {}
        }
    }

    /// Arrastre de la etiqueta: el grupo entero va al hueco `to_index`.
    pub(super) fn group_moved(&mut self, raw: u64, to_index: usize) {
        if let Some(group) = self.find_group(raw)
            && self.strip.move_group(group, to_index)
        {
            self.groups_changed();
        }
    }

    pub(super) fn group_rename(&mut self, raw: u64, name: &str) {
        if let Some(group) = self.find_group(raw)
            && self.strip.rename_group(group, name)
        {
            self.groups_changed();
        }
    }

    /// Color elegido en el menú, por posición en la paleta de la interfaz.
    pub(super) fn group_color(&mut self, raw: u64, index: usize) {
        let Some(color) = GroupColor::ALL.get(index).copied() else {
            return;
        };
        if let Some(group) = self.find_group(raw)
            && self.strip.set_group_color(group, color)
        {
            self.groups_changed();
        }
    }

    /// "Nueva pestaña en el grupo": una pestaña nueva al final del grupo, en su contexto.
    pub(super) fn group_new_tab(&mut self, raw: u64) {
        let Some(group) = self.find_group(raw) else {
            return;
        };
        let Some(last) = self.strip.group_tabs(group).last().copied() else {
            return;
        };
        let context = self.strip.get(last).map_or(self.context, |t| t.context());
        // La pestaña que va justo después de otra de un grupo entra a ese grupo.
        self.open_tab_at("", OpenPosition::AfterTab(last), context);
        self.groups_changed();
    }

    /// "Desagrupar": las pestañas se quedan donde están.
    pub(super) fn group_ungroup(&mut self, raw: u64) {
        if let Some(group) = self.find_group(raw)
            && self.strip.ungroup(group)
        {
            self.groups_changed();
        }
    }

    /// "Cerrar el grupo": cada pestaña se cierra por el camino normal; el grupo desaparece al
    /// cerrarse la última.
    pub(super) fn group_close(&mut self, raw: u64) {
        let Some(group) = self.find_group(raw) else {
            return;
        };
        let doomed = self.strip.ids_to_close_group(group);
        let count = doomed.len();
        for id in doomed {
            self.close_tab(id);
        }
        self.groups_changed();
        self.say_closed(count);
    }

    /// "Agregar a un grupo nuevo": grupo con la pestaña, sin nombre y con el color que toca de
    /// la paleta (como Chrome); enseguida se pide el nombre y, si se deja vacío o se cancela,
    /// queda sin nombre.
    pub(super) fn tab_new_group(&mut self, raw: u64) {
        let Some(id) = self.find_tab(raw) else {
            return;
        };
        let used: Vec<GroupColor> = self.strip.groups().iter().map(TabGroup::color).collect();
        let Some(group) = self
            .strip
            .create_group(&[id], "", next_color(&used))
            .map(GroupId::get)
        else {
            return;
        };
        self.groups_changed();
        if let Some(name) = self.window.prompt_group_name("")
            && !name.is_empty()
        {
            self.group_rename(group, &name);
        }
    }

    /// "Agregar al grupo" del menú de una pestaña.
    pub(super) fn tab_add_to_group(&mut self, raw: u64, group: u64) {
        let (Some(id), Some(group)) = (self.find_tab(raw), self.find_group(group)) else {
            return;
        };
        if self.strip.add_to_group(id, group) {
            self.groups_changed();
        }
    }

    /// "Quitar del grupo" del menú de una pestaña.
    pub(super) fn tab_remove_from_group(&mut self, raw: u64) {
        if let Some(id) = self.find_tab(raw)
            && self.strip.remove_from_group(id)
        {
            self.groups_changed();
        }
    }
}

/// Texto de la pestaña `id` para depurar sin nombres: su posición y la de su grupo.
#[cfg(test)]
fn describe(strip: &TabStrip, id: tn_tabs::TabId) -> (Option<usize>, Option<u64>) {
    (strip.index_of(id), strip.group_of(id).map(GroupId::get))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_follows_the_model_order() {
        let p = palette();
        assert_eq!(p.len(), GroupColor::ALL.len());
        for (info, color) in p.iter().zip(GroupColor::ALL) {
            assert_eq!(info.name, color.name());
            assert_eq!(info.rgb, color.rgb());
            assert_eq!(info.rgb_night, color.rgb_night());
        }
        assert_eq!(color_index(GroupColor::Coral), 2);
    }

    #[test]
    fn new_groups_take_the_first_unused_color_then_rotate() {
        assert_eq!(next_color(&[]), GroupColor::Marino);
        assert_eq!(
            next_color(&[GroupColor::Marino, GroupColor::Coral]),
            GroupColor::Turquesa
        );
        let all: Vec<GroupColor> = GroupColor::ALL.to_vec();
        assert_eq!(next_color(&all), GroupColor::Marino);
        let nine: Vec<GroupColor> = GroupColor::ALL
            .iter()
            .copied()
            .chain([GroupColor::Marino])
            .collect();
        assert_eq!(next_color(&nine), GroupColor::Turquesa);
    }

    #[test]
    fn items_mirror_the_strip() {
        let mut strip = TabStrip::new();
        let a = strip.open("a", OpenPosition::End, true);
        let b = strip.open("b", OpenPosition::End, false);
        let g = strip
            .create_group(&[a, b], "Trabajo", GroupColor::Verde)
            .unwrap();
        let shown = items(&strip);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id, g.get());
        assert_eq!(shown[0].name, "Trabajo");
        assert_eq!(shown[0].color, color_index(GroupColor::Verde));
        assert!(!shown[0].collapsed);
        assert_eq!(describe(&strip, a), (Some(0), Some(g.get())));
    }
}

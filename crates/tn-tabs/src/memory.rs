//! Política de memoria de pestañas: decide cuáles se suspenden o se descargan.
//!
//! Lógica pura: no lee el reloj ni toca el sistema. Quien integra entrega el estado
//! de cada pestaña y ejecuta las órdenes que se devuelven.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::time::Duration;

use crate::TabId;

/// Ajustes de la política de memoria.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemorySettings {
    /// Máximo de pestañas con vista (vivas y suspendidas), contando la activa.
    /// Mínimo efectivo 1.
    pub max_live_tabs: usize,
    /// Tiempo oculta tras el cual una pestaña viva se suspende.
    pub suspend_after: Duration,
    /// Tiempo oculta tras el cual una pestaña con vista se descarga.
    pub discard_after: Duration,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            max_live_tabs: 6,
            suspend_after: Duration::from_secs(10 * 60),
            discard_after: Duration::from_secs(30 * 60),
        }
    }
}

/// Carga de memoria del sistema (en %) desde la cual se suspende antes (plazo a la mitad).
pub const HIGH_LOAD_PERCENT: u32 = 80;
/// Carga de memoria del sistema (en %) desde la cual se suspende a la cuarta parte del plazo
/// y se descarga a la mitad.
pub const CRITICAL_LOAD_PERCENT: u32 = 90;
/// Con presión, una pestaña no se suspende antes de esto oculta.
pub const MIN_SUSPEND_UNDER_PRESSURE: Duration = Duration::from_secs(2 * 60);
/// Con presión, una pestaña no se descarga antes de esto oculta. Descargar obliga a recargar
/// la página al volver (Gmail tarda), así que se acorta mucho menos que suspender.
pub const MIN_DISCARD_UNDER_PRESSURE: Duration = Duration::from_secs(15 * 60);

/// Presión de memoria del equipo. Solo acorta plazos; nunca los alarga ni cambia el límite
/// de pestañas vivas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryPressure {
    /// Menos de 80 % de carga, o carga desconocida: plazos normales.
    #[default]
    Normal,
    /// De 80 a 89 %: suspender a la mitad del plazo; descargar, sin cambio.
    High,
    /// 90 % o más: suspender a la cuarta parte; descargar, a la mitad.
    Critical,
}

impl MemoryPressure {
    /// Presión para el porcentaje de carga de memoria del sistema. Sin dato, normal: ante la
    /// duda no se acorta nada.
    pub fn from_load(load_percent: Option<u32>) -> Self {
        match load_percent {
            Some(load) if load >= CRITICAL_LOAD_PERCENT => Self::Critical,
            Some(load) if load >= HIGH_LOAD_PERCENT => Self::High,
            _ => Self::Normal,
        }
    }

    /// Por cuánto se divide el plazo para suspender. Suspender congela la página sin perderla.
    fn suspend_divisor(self) -> u32 {
        match self {
            Self::Normal => 1,
            Self::High => 2,
            Self::Critical => 4,
        }
    }

    /// Por cuánto se divide el plazo para descargar. Descargar obliga a recargar al volver.
    fn discard_divisor(self) -> u32 {
        match self {
            Self::Normal | Self::High => 1,
            Self::Critical => 2,
        }
    }

    /// Hay presión (alta o crítica).
    pub fn is_pressured(self) -> bool {
        self != Self::Normal
    }
}

/// Acorta un plazo según la presión sin bajar de `floor`, y sin pasar nunca del plazo base:
/// si el base ya es menor que el mínimo, se respeta el base.
fn shorten(base: Duration, divisor: u32, floor: Duration) -> Duration {
    (base / divisor).max(floor.min(base))
}

/// Ajustes efectivos bajo presión. Con presión normal devuelve los mismos ajustes. El límite
/// de pestañas vivas no cambia.
pub fn effective_settings(base: &MemorySettings, pressure: MemoryPressure) -> MemorySettings {
    MemorySettings {
        max_live_tabs: base.max_live_tabs,
        suspend_after: shorten(
            base.suspend_after,
            pressure.suspend_divisor(),
            MIN_SUSPEND_UNDER_PRESSURE,
        ),
        discard_after: shorten(
            base.discard_after,
            pressure.discard_divisor(),
            MIN_DISCARD_UNDER_PRESSURE,
        ),
    }
}

/// Plazo de descarga de una página interna sin estado (nueva pestaña, ayuda, descargas): al
/// volver se arma de nuevo en un instante desde los archivos del programa, así que no tiene
/// sentido que guarde un proceso del motor por media hora.
pub const STATELESS_DISCARD_AFTER: Duration = Duration::from_secs(3 * 60);

/// Estado de la vista web de una pestaña.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewState {
    /// Sin vista: descargada o nunca cargada.
    None,
    /// En memoria y corriendo.
    Live,
    /// En pausa; vuelve al instante.
    Suspended,
}

/// Lo que la política necesita saber de una pestaña.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabMemoryInfo {
    pub id: TabId,
    pub state: ViewState,
    pub is_active: bool,
    /// Cuánto lleva sin ser la pestaña activa. Cero si es la activa.
    pub hidden_for: Duration,
    /// No se toca: reproduce audio, está cargando o la protege otra regla.
    pub protected: bool,
    /// WebView2 no quiso suspenderla. No se vuelve a pedir; solo cuenta su plazo de descarga.
    pub suspend_refused: bool,
    /// Muestra una página interna sin estado: se descarga a los [`STATELESS_DISCARD_AFTER`].
    pub stateless: bool,
}

/// Plazo de descarga de `tab`: el general, o el corto si su página no tiene estado.
fn discard_after(settings: &MemorySettings, tab: &TabMemoryInfo) -> Duration {
    if tab.stateless {
        settings.discard_after.min(STATELESS_DISCARD_AFTER)
    } else {
        settings.discard_after
    }
}

/// Orden que quien integra debe ejecutar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryAction {
    Suspend(TabId),
    Discard(TabId),
}

/// Quita ids repetidos conservando la primera aparición.
fn dedup(tabs: &[TabMemoryInfo]) -> Vec<TabMemoryInfo> {
    let mut seen = HashSet::new();
    tabs.iter()
        .filter(|tab| seen.insert(tab.id))
        .copied()
        .collect()
}

/// Una pestaña sobre la que se puede actuar.
fn is_touchable(tab: &TabMemoryInfo) -> bool {
    !tab.is_active && !tab.protected && tab.state != ViewState::None
}

/// Órdenes a ejecutar ahora.
pub fn plan_memory(settings: &MemorySettings, tabs: &[TabMemoryInfo]) -> Vec<MemoryAction> {
    let tabs = dedup(tabs);
    let max_live = settings.max_live_tabs.max(1);

    let mut discards: Vec<&TabMemoryInfo> = Vec::new();
    let mut suspends: Vec<&TabMemoryInfo> = Vec::new();
    // Candidatas al límite: tocables que no se descargaron por plazo.
    let mut candidates: Vec<&TabMemoryInfo> = Vec::new();
    let mut with_view = 0usize;

    for tab in &tabs {
        if tab.state != ViewState::None {
            with_view += 1;
        }
        if !is_touchable(tab) {
            continue;
        }
        if tab.hidden_for >= discard_after(settings, tab) {
            discards.push(tab);
            with_view -= 1;
        } else {
            candidates.push(tab);
        }
    }

    // Límite: se descargan las más antiguas entre las candidatas.
    if with_view > max_live {
        candidates.sort_by_key(|tab| (Reverse(tab.hidden_for), tab.id));
        let excess = with_view - max_live;
        let take = excess.min(candidates.len());
        discards.extend(candidates.drain(..take));
    }

    for tab in candidates {
        if tab.state == ViewState::Live
            && !tab.suspend_refused
            && tab.hidden_for >= settings.suspend_after
        {
            suspends.push(tab);
        }
    }

    let order = |tab: &&TabMemoryInfo| (Reverse(tab.hidden_for), tab.id);
    discards.sort_by_key(order);
    suspends.sort_by_key(order);

    discards
        .into_iter()
        .map(|tab| MemoryAction::Discard(tab.id))
        .chain(
            suspends
                .into_iter()
                .map(|tab| MemoryAction::Suspend(tab.id)),
        )
        .collect()
}

/// Cuánto falta para que venza el próximo plazo de alguna pestaña. `None` si ninguna
/// tiene un plazo pendiente; cero si alguno ya venció.
pub fn next_check_in(settings: &MemorySettings, tabs: &[TabMemoryInfo]) -> Option<Duration> {
    let mut best: Option<Duration> = None;

    for tab in dedup(tabs).iter().filter(|tab| is_touchable(tab)) {
        let discard = discard_after(settings, tab);
        let first_deadline = settings.suspend_after.min(discard);
        let remaining = match tab.state {
            ViewState::Live if tab.suspend_refused => discard.saturating_sub(tab.hidden_for),
            ViewState::Live => {
                if tab.hidden_for >= first_deadline {
                    // Suspensión o descarga ya vencida.
                    Duration::ZERO
                } else {
                    first_deadline - tab.hidden_for
                }
            }
            ViewState::Suspended => discard.saturating_sub(tab.hidden_for),
            ViewState::None => continue,
        };
        best = Some(best.map_or(remaining, |current| current.min(remaining)));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OpenPosition, TabStrip};

    const MIN: u64 = 60;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn settings(max: usize, suspend: u64, discard: u64) -> MemorySettings {
        MemorySettings {
            max_live_tabs: max,
            suspend_after: secs(suspend),
            discard_after: secs(discard),
        }
    }

    fn ids(n: usize) -> Vec<TabId> {
        let mut strip = TabStrip::default();
        (0..n)
            .map(|_| strip.open("https://example.com", OpenPosition::End, false))
            .collect()
    }

    fn tab(id: TabId, state: ViewState, hidden: u64) -> TabMemoryInfo {
        TabMemoryInfo {
            id,
            state,
            is_active: false,
            hidden_for: secs(hidden),
            protected: false,
            suspend_refused: false,
            stateless: false,
        }
    }

    fn active(id: TabId, state: ViewState) -> TabMemoryInfo {
        TabMemoryInfo {
            is_active: true,
            hidden_for: Duration::ZERO,
            ..tab(id, state, 0)
        }
    }

    fn protected(id: TabId, state: ViewState, hidden: u64) -> TabMemoryInfo {
        TabMemoryInfo {
            protected: true,
            ..tab(id, state, hidden)
        }
    }

    #[test]
    fn default_values() {
        let s = MemorySettings::default();
        assert_eq!(s.max_live_tabs, 6);
        assert_eq!(s.suspend_after, secs(10 * MIN));
        assert_eq!(s.discard_after, secs(30 * MIN));
    }

    #[test]
    fn nothing_to_do_when_recent() {
        let i = ids(3);
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::Live, 10),
            tab(i[2], ViewState::Suspended, 20),
        ];
        assert!(plan_memory(&MemorySettings::default(), &tabs).is_empty());
    }

    #[test]
    fn empty_list() {
        assert!(plan_memory(&MemorySettings::default(), &[]).is_empty());
        assert_eq!(next_check_in(&MemorySettings::default(), &[]), None);
    }

    #[test]
    fn suspends_at_exact_deadline_not_before() {
        let i = ids(1);
        let s = settings(6, 300, 1800);
        assert!(plan_memory(&s, &[tab(i[0], ViewState::Live, 299)]).is_empty());
        assert_eq!(
            plan_memory(&s, &[tab(i[0], ViewState::Live, 300)]),
            vec![MemoryAction::Suspend(i[0])]
        );
    }

    #[test]
    fn does_not_suspend_twice() {
        let i = ids(1);
        let s = settings(6, 300, 1800);
        assert!(plan_memory(&s, &[tab(i[0], ViewState::Suspended, 600)]).is_empty());
    }

    #[test]
    fn discards_from_live_and_suspended() {
        let i = ids(2);
        let s = settings(6, 300, 1800);
        let tabs = [
            tab(i[0], ViewState::Live, 1800),
            tab(i[1], ViewState::Suspended, 1800),
        ];
        assert_eq!(
            plan_memory(&s, &tabs),
            vec![MemoryAction::Discard(i[0]), MemoryAction::Discard(i[1])]
        );
        assert!(
            plan_memory(&s, &[tab(i[0], ViewState::Live, 1799)])
                .iter()
                .all(|a| matches!(a, MemoryAction::Suspend(_)))
        );
    }

    #[test]
    fn active_and_protected_are_untouchable() {
        let i = ids(2);
        let s = settings(1, 300, 1800);
        let mut a = active(i[0], ViewState::Live);
        a.hidden_for = secs(99_999);
        let tabs = [a, protected(i[1], ViewState::Live, 99_999)];
        assert!(plan_memory(&s, &tabs).is_empty());
    }

    #[test]
    fn none_state_is_ignored() {
        let i = ids(1);
        let s = settings(1, 300, 1800);
        assert!(plan_memory(&s, &[tab(i[0], ViewState::None, 99_999)]).is_empty());
    }

    #[test]
    fn limit_discards_oldest() {
        let i = ids(4);
        let s = settings(2, 10_000, 20_000);
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::Live, 10),
            tab(i[2], ViewState::Live, 30),
            tab(i[3], ViewState::Suspended, 20),
        ];
        // 4 con vista, máximo 2: se descargan las 2 más antiguas.
        assert_eq!(
            plan_memory(&s, &tabs),
            vec![MemoryAction::Discard(i[2]), MemoryAction::Discard(i[3])]
        );
    }

    #[test]
    fn limit_ties_by_lowest_id() {
        let i = ids(3);
        let s = settings(2, 10_000, 20_000);
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[2], ViewState::Live, 50),
            tab(i[1], ViewState::Live, 50),
        ];
        assert_eq!(plan_memory(&s, &tabs), vec![MemoryAction::Discard(i[1])]);
    }

    #[test]
    fn limit_counts_protected_and_active() {
        let i = ids(4);
        let s = settings(3, 10_000, 20_000);
        let tabs = [
            active(i[0], ViewState::Live),
            protected(i[1], ViewState::Live, 500),
            tab(i[2], ViewState::Live, 10),
            tab(i[3], ViewState::Live, 20),
        ];
        assert_eq!(plan_memory(&s, &tabs), vec![MemoryAction::Discard(i[3])]);
    }

    #[test]
    fn limit_ignores_none_tabs() {
        let i = ids(3);
        let s = settings(2, 10_000, 20_000);
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::None, 500),
            tab(i[2], ViewState::Live, 10),
        ];
        assert!(plan_memory(&s, &tabs).is_empty());
    }

    #[test]
    fn limit_deadline_discards_count_first() {
        let i = ids(3);
        let s = settings(2, 100, 1000);
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::Live, 2000),
            tab(i[2], ViewState::Live, 10),
        ];
        // La descarga por plazo ya cumple el límite; la otra no se descarga.
        assert_eq!(plan_memory(&s, &tabs), vec![MemoryAction::Discard(i[1])]);
    }

    #[test]
    fn limit_unreachable_with_only_untouchables() {
        let i = ids(3);
        let s = settings(1, 10_000, 20_000);
        let tabs = [
            active(i[0], ViewState::Live),
            protected(i[1], ViewState::Live, 5),
            protected(i[2], ViewState::Suspended, 5),
        ];
        assert!(plan_memory(&s, &tabs).is_empty());
    }

    #[test]
    fn discard_replaces_suspend() {
        let i = ids(3);
        let s = settings(2, 100, 10_000);
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::Live, 500),
            tab(i[2], ViewState::Live, 200),
        ];
        // Ambas pasan el plazo de suspensión; el límite descarga la más antigua.
        assert_eq!(
            plan_memory(&s, &tabs),
            vec![MemoryAction::Discard(i[1]), MemoryAction::Suspend(i[2])]
        );
    }

    #[test]
    fn result_order_discards_first_then_suspends() {
        let i = ids(5);
        let s = settings(10, 100, 1000);
        let tabs = [
            tab(i[0], ViewState::Live, 200),
            tab(i[1], ViewState::Live, 1500),
            tab(i[2], ViewState::Live, 400),
            tab(i[3], ViewState::Suspended, 3000),
            tab(i[4], ViewState::Live, 200),
        ];
        assert_eq!(
            plan_memory(&s, &tabs),
            vec![
                MemoryAction::Discard(i[3]),
                MemoryAction::Discard(i[1]),
                MemoryAction::Suspend(i[2]),
                MemoryAction::Suspend(i[0]),
                MemoryAction::Suspend(i[4]),
            ]
        );
    }

    #[test]
    fn independent_of_input_order() {
        let i = ids(6);
        let s = settings(3, 100, 1000);
        let tabs = vec![
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::Live, 200),
            tab(i[2], ViewState::Live, 200),
            tab(i[3], ViewState::Suspended, 900),
            protected(i[4], ViewState::Live, 5000),
            tab(i[5], ViewState::Live, 1200),
        ];
        let expected = plan_memory(&s, &tabs);
        let mut reversed = tabs.clone();
        reversed.reverse();
        assert_eq!(plan_memory(&s, &reversed), expected);
        let mut rotated = tabs.clone();
        rotated.rotate_left(2);
        assert_eq!(plan_memory(&s, &rotated), expected);
    }

    #[test]
    fn max_live_zero_is_one() {
        let i = ids(2);
        let s = settings(0, 10_000, 20_000);
        let tabs = [active(i[0], ViewState::Live), tab(i[1], ViewState::Live, 5)];
        assert_eq!(plan_memory(&s, &tabs), vec![MemoryAction::Discard(i[1])]);
        assert!(plan_memory(&s, &tabs[..1]).is_empty());
    }

    #[test]
    fn discard_before_suspend_wins() {
        let i = ids(1);
        let s = settings(6, 1000, 100);
        assert_eq!(
            plan_memory(&s, &[tab(i[0], ViewState::Live, 100)]),
            vec![MemoryAction::Discard(i[0])]
        );
        assert!(plan_memory(&s, &[tab(i[0], ViewState::Live, 99)]).is_empty());
    }

    #[test]
    fn duplicate_ids_count_first_only() {
        let i = ids(1);
        let s = settings(6, 100, 1000);
        let tabs = [
            tab(i[0], ViewState::Live, 10),
            tab(i[0], ViewState::Live, 5000),
        ];
        assert!(plan_memory(&s, &tabs).is_empty());
        assert_eq!(next_check_in(&s, &tabs), Some(secs(90)));
    }

    #[test]
    fn several_active_do_not_panic() {
        let i = ids(2);
        let s = settings(1, 100, 1000);
        let tabs = [active(i[0], ViewState::Live), active(i[1], ViewState::Live)];
        assert!(plan_memory(&s, &tabs).is_empty());
    }

    #[test]
    fn next_check_without_candidates() {
        let i = ids(3);
        let s = settings(6, 100, 1000);
        let tabs = [
            active(i[0], ViewState::Live),
            protected(i[1], ViewState::Live, 5),
            tab(i[2], ViewState::None, 5),
        ];
        assert_eq!(next_check_in(&s, &tabs), None);
    }

    #[test]
    fn next_check_pending_suspend() {
        let i = ids(1);
        let s = settings(6, 100, 1000);
        assert_eq!(
            next_check_in(&s, &[tab(i[0], ViewState::Live, 40)]),
            Some(secs(60))
        );
    }

    #[test]
    fn next_check_pending_discard() {
        let i = ids(1);
        let s = settings(6, 100, 1000);
        assert_eq!(
            next_check_in(&s, &[tab(i[0], ViewState::Suspended, 400)]),
            Some(secs(600))
        );
    }

    #[test]
    fn next_check_mixed_returns_smallest() {
        let i = ids(3);
        let s = settings(6, 100, 1000);
        let tabs = [
            tab(i[0], ViewState::Live, 10),
            tab(i[1], ViewState::Suspended, 990),
            tab(i[2], ViewState::Live, 50),
        ];
        assert_eq!(next_check_in(&s, &tabs), Some(secs(10)));
    }

    #[test]
    fn next_check_expired_is_zero() {
        let i = ids(2);
        let s = settings(6, 100, 1000);
        assert_eq!(
            next_check_in(&s, &[tab(i[0], ViewState::Live, 100)]),
            Some(Duration::ZERO)
        );
        assert_eq!(
            next_check_in(
                &s,
                &[
                    tab(i[0], ViewState::Suspended, 1000),
                    tab(i[1], ViewState::Live, 1)
                ]
            ),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn refused_suspension_is_not_retried_but_still_discards() {
        let i = ids(1);
        let s = settings(6, 100, 1000);
        let refused = TabMemoryInfo {
            suspend_refused: true,
            ..tab(i[0], ViewState::Live, 400)
        };
        // Sin orden repetida y sin revisión inmediata: la próxima es la descarga.
        assert!(plan_memory(&s, &[refused]).is_empty());
        assert_eq!(next_check_in(&s, &[refused]), Some(secs(600)));
        let late = TabMemoryInfo {
            hidden_for: secs(1000),
            ..refused
        };
        assert_eq!(plan_memory(&s, &[late]), vec![MemoryAction::Discard(i[0])]);
    }

    #[test]
    fn pressure_thresholds() {
        use MemoryPressure::*;
        assert_eq!(MemoryPressure::from_load(None), Normal);
        assert_eq!(MemoryPressure::from_load(Some(0)), Normal);
        assert_eq!(MemoryPressure::from_load(Some(79)), Normal);
        assert_eq!(MemoryPressure::from_load(Some(80)), High);
        assert_eq!(MemoryPressure::from_load(Some(89)), High);
        assert_eq!(MemoryPressure::from_load(Some(90)), Critical);
        assert_eq!(MemoryPressure::from_load(Some(100)), Critical);
        assert!(!Normal.is_pressured() && High.is_pressured() && Critical.is_pressured());
    }

    #[test]
    fn normal_pressure_keeps_settings() {
        let base = MemorySettings::default();
        assert_eq!(effective_settings(&base, MemoryPressure::Normal), base);
    }

    #[test]
    fn pressure_shortens_defaults() {
        let base = MemorySettings::default();
        let high = effective_settings(&base, MemoryPressure::High);
        assert_eq!(high.suspend_after, secs(5 * MIN));
        // Descargar obliga a recargar: con presión alta el plazo no cambia.
        assert_eq!(high.discard_after, secs(30 * MIN));
        let critical = effective_settings(&base, MemoryPressure::Critical);
        assert_eq!(critical.suspend_after, secs(150));
        assert_eq!(critical.discard_after, secs(15 * MIN));
        // El límite de pestañas vivas no se toca.
        assert_eq!(high.max_live_tabs, 6);
        assert_eq!(critical.max_live_tabs, 6);
    }

    #[test]
    fn pressure_respects_minimums() {
        let base = settings(6, 4 * MIN, 20 * MIN);
        let critical = effective_settings(&base, MemoryPressure::Critical);
        assert_eq!(critical.suspend_after, MIN_SUSPEND_UNDER_PRESSURE);
        assert_eq!(critical.discard_after, MIN_DISCARD_UNDER_PRESSURE);
    }

    #[test]
    fn pressure_never_exceeds_base() {
        // Un plazo base menor que el mínimo se queda como está.
        let base = settings(6, 10, 60);
        let critical = effective_settings(&base, MemoryPressure::Critical);
        assert_eq!(critical.suspend_after, secs(10));
        assert_eq!(critical.discard_after, secs(60));
        let high = effective_settings(&base, MemoryPressure::High);
        assert_eq!(high.discard_after, secs(60));
    }

    #[test]
    fn pressure_makes_plan_act_sooner_but_not_on_untouchables() {
        let i = ids(4);
        let base = MemorySettings::default();
        let tabs = [
            active(i[0], ViewState::Live),
            tab(i[1], ViewState::Live, 6 * MIN),
            protected(i[2], ViewState::Live, 99_999),
            tab(i[3], ViewState::Live, 20),
        ];
        assert!(plan_memory(&base, &tabs).is_empty());
        let eff = effective_settings(&base, MemoryPressure::High);
        assert_eq!(plan_memory(&eff, &tabs), vec![MemoryAction::Suspend(i[1])]);
    }

    #[test]
    fn next_check_shrinks_under_pressure() {
        let i = ids(1);
        let base = MemorySettings::default();
        let tabs = [tab(i[0], ViewState::Live, 0)];
        assert_eq!(next_check_in(&base, &tabs), Some(secs(10 * MIN)));
        let eff = effective_settings(&base, MemoryPressure::Critical);
        assert_eq!(next_check_in(&eff, &tabs), Some(secs(150)));
    }

    #[test]
    fn next_check_discard_smaller_than_suspend() {
        let i = ids(1);
        let s = settings(6, 1000, 100);
        assert_eq!(
            next_check_in(&s, &[tab(i[0], ViewState::Live, 30)]),
            Some(secs(70))
        );
    }

    #[test]
    fn stateless_internal_page_is_discarded_early() {
        let a = ids(1)[0];
        let s = MemorySettings::default();
        let page = TabMemoryInfo {
            stateless: true,
            ..tab(a, ViewState::Live, 2 * MIN)
        };
        // Antes de los 3 min no se toca, y la próxima revisión es justo a los 3 min.
        assert!(plan_memory(&s, &[page]).is_empty());
        assert_eq!(next_check_in(&s, &[page]), Some(secs(MIN)));
        let late = TabMemoryInfo {
            hidden_for: secs(3 * MIN),
            ..page
        };
        assert_eq!(plan_memory(&s, &[late]), vec![MemoryAction::Discard(a)]);
        // Una página normal con el mismo tiempo oculta sigue viva.
        let normal = TabMemoryInfo {
            stateless: false,
            ..late
        };
        assert!(plan_memory(&s, &[normal]).is_empty());
    }
}

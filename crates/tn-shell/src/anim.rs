//! Animaciones de la interfaz: curvas de tiempo y valores que se acercan a una meta.
//!
//! Lógica pura: nada de Win32 ni de reloj propio. Quien la usa pasa el instante actual en
//! milisegundos, así las pruebas controlan el tiempo.

use crate::layout::Target;

/// Duración del cambio de color de fondo en hover y presionado.
pub const HOVER_MS: u64 = 160;
/// Duración del giro de los íconos.
pub const SPIN_ICON_MS: u64 = 200;
/// Duración del crecimiento del indicador de la pestaña activa.
pub const INDICATOR_MS: u64 = 200;
/// Duración del ajuste del desplazamiento para ver la pestaña activa.
pub const SCROLL_MS: u64 = 160;
/// Giro del ícono del botón + al entrar el ratón.
pub const PLUS_ROTATION_DEG: f32 = 90.0;
/// Giro del ícono del botón de tema al entrar el ratón.
pub const THEME_ROTATION_DEG: f32 = 20.0;
/// Una vuelta del giro de carga.
pub const LOAD_SPIN_PERIOD_MS: u64 = 1000;
/// Ciclo de la barra de carga.
pub const LOAD_BAR_PERIOD_MS: u64 = 1200;
/// Parte del ancho que ocupa el segmento de la barra de carga.
pub const LOAD_BAR_FRACTION: f32 = 0.28;

/// Entrada y salida suaves (cúbica), de 0 a 1.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Salida suave (cúbica), de 0 a 1.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Valor que viaja hacia una meta en un tiempo fijo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fader {
    from: f32,
    to: f32,
    start: u64,
    duration: u64,
}

impl Fader {
    /// Un valor quieto en `value`.
    pub const fn at(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: 0,
            duration: 0,
        }
    }

    /// Valor en el instante `now`.
    pub fn value(&self, now: u64) -> f32 {
        if self.duration == 0 || now >= self.start + self.duration {
            return self.to;
        }
        let t = now.saturating_sub(self.start) as f32 / self.duration as f32;
        self.from + (self.to - self.from) * ease_out(t)
    }

    /// Meta actual.
    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn is_running(&self, now: u64) -> bool {
        self.duration > 0 && now < self.start + self.duration
    }

    /// Cambia la meta. Parte del valor que tenga en `now`, así un cambio a medio camino no
    /// da saltos. Con `duration == 0` el cambio es inmediato.
    pub fn set(&mut self, to: f32, now: u64, duration: u64) {
        if (to - self.to).abs() < f32::EPSILON {
            return;
        }
        self.from = if duration == 0 { to } else { self.value(now) };
        self.to = to;
        self.start = now;
        self.duration = duration;
    }

    /// Reinicia en `from` y viaja a `to` (para animaciones que siempre parten de cero).
    pub fn restart(&mut self, from: f32, to: f32, now: u64, duration: u64) {
        self.from = from;
        self.to = to;
        self.start = now;
        self.duration = duration;
    }
}

/// Estado animado de la interfaz.
#[derive(Debug, Clone)]
pub struct Anim {
    /// Nivel de resaltado (0 a 1) de cada elemento que lo tiene.
    hovers: Vec<(Target, Fader)>,
    /// Giro del ícono del botón + (0 a 1 de [`PLUS_ROTATION_DEG`]).
    pub plus_rotation: Fader,
    /// Giro del ícono del botón de tema (0 a 1 de [`THEME_ROTATION_DEG`]).
    pub theme_rotation: Fader,
    /// Foco del campo de dirección (0 sin foco, 1 con foco).
    pub focus: Fader,
    /// Crecimiento del indicador de la pestaña activa (0 a 1).
    pub indicator: Fader,
    /// Pestaña a la que pertenece `indicator`.
    pub indicator_tab: Option<u64>,
    /// Desplazamiento horizontal de la barra de pestañas, en DIP.
    pub scroll: Fader,
}

impl Default for Anim {
    fn default() -> Self {
        Self {
            hovers: Vec::new(),
            plus_rotation: Fader::at(0.0),
            theme_rotation: Fader::at(0.0),
            focus: Fader::at(0.0),
            indicator: Fader::at(1.0),
            indicator_tab: None,
            scroll: Fader::at(0.0),
        }
    }
}

/// Elementos que deben quedar resaltados cuando el puntero está sobre `target`.
fn lit(target: Target) -> [Option<Target>; 2] {
    match target {
        Target::None | Target::Address => [None, None],
        // Estar sobre la X también resalta la pestaña.
        Target::TabClose(i) => [Some(Target::TabClose(i)), Some(Target::Tab(i))],
        Target::TabAudio(i) => [Some(Target::TabAudio(i)), Some(Target::Tab(i))],
        other => [Some(other), None],
    }
}

impl Anim {
    /// Nivel de resaltado de `target` en `now`.
    pub fn level(&self, target: Target, now: u64) -> f32 {
        self.hovers
            .iter()
            .find(|(t, _)| *t == target)
            .map_or(0.0, |(_, f)| f.value(now))
    }

    /// Apunta cada resaltado a su meta según dónde esté el puntero.
    /// `animate` es falso cuando las animaciones del sistema están desactivadas.
    pub fn retarget_hover(&mut self, hover: Target, now: u64, animate: bool) {
        let duration = if animate { HOVER_MS } else { 0 };
        let spin = if animate { SPIN_ICON_MS } else { 0 };
        let wanted = lit(hover);
        for (target, fader) in &mut self.hovers {
            let on = wanted.contains(&Some(*target));
            fader.set(if on { 1.0 } else { 0.0 }, now, duration);
        }
        for target in wanted.into_iter().flatten() {
            if !self.hovers.iter().any(|(t, _)| *t == target) {
                let mut fader = Fader::at(0.0);
                fader.set(1.0, now, duration);
                self.hovers.push((target, fader));
            }
        }
        self.hovers
            .retain(|(_, f)| f.target() > 0.0 || f.is_running(now));
        self.plus_rotation
            .set(if hover == Target::NewTab { 1.0 } else { 0.0 }, now, spin);
        self.theme_rotation
            .set(if hover == Target::Theme { 1.0 } else { 0.0 }, now, spin);
    }

    /// Olvida todos los resaltados (al cambiar las pestañas).
    pub fn clear_hover(&mut self) {
        self.hovers.clear();
    }

    /// Elementos que se mueven en `now` y se pueden repintar por separado: resaltados, giros
    /// de los botones + y de tema, y el marco del campo de dirección. No incluye el indicador de
    /// la pestaña activa (se ubica por `indicator_tab`). `None` si se mueve el desplazamiento de
    /// las pestañas, que corre la franja entera.
    pub fn moving_targets(&self, now: u64) -> Option<Vec<Target>> {
        if self.scroll.is_running(now) {
            return None;
        }
        let mut out: Vec<Target> = self
            .hovers
            .iter()
            .filter(|(_, f)| f.is_running(now))
            .map(|(t, _)| *t)
            .collect();
        if self.plus_rotation.is_running(now) {
            out.push(Target::NewTab);
        }
        if self.theme_rotation.is_running(now) {
            out.push(Target::Theme);
        }
        if self.focus.is_running(now) {
            out.push(Target::Address);
        }
        Some(out)
    }

    /// Hay algo moviéndose en `now`.
    pub fn is_running(&self, now: u64) -> bool {
        self.hovers.iter().any(|(_, f)| f.is_running(now))
            || self.plus_rotation.is_running(now)
            || self.theme_rotation.is_running(now)
            || self.focus.is_running(now)
            || self.indicator.is_running(now)
            || self.scroll.is_running(now)
    }
}

/// Ángulo del giro de carga, en grados (0 a 360). Quieto si las animaciones están apagadas.
pub fn spin_angle(now: u64, animate: bool) -> f32 {
    if !animate {
        return 0.0;
    }
    (now % LOAD_SPIN_PERIOD_MS) as f32 / LOAD_SPIN_PERIOD_MS as f32 * 360.0
}

/// Segmento de la barra de carga: `(x, ancho)` en DIP, ya recortado al ancho de la barra.
/// En movimiento recorre la barra de izquierda a derecha con aceleración y frenado suaves.
/// Con animaciones apagadas queda un segmento fijo centrado.
pub fn loading_segment(width: f32, now: u64, animate: bool) -> (f32, f32) {
    let seg = width * LOAD_BAR_FRACTION;
    if !animate {
        return ((width - seg) / 2.0, seg);
    }
    let phase = (now % LOAD_BAR_PERIOD_MS) as f32 / LOAD_BAR_PERIOD_MS as f32;
    let x = -seg + (width + seg) * ease_in_out(phase);
    let left = x.max(0.0);
    let right = (x + seg).min(width);
    (left, (right - left).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves_hit_their_ends() {
        for f in [ease_in_out, ease_out] {
            assert_eq!(f(0.0), 0.0);
            assert_eq!(f(1.0), 1.0);
            assert_eq!(f(-3.0), 0.0);
            assert_eq!(f(9.0), 1.0);
        }
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
        // Entra despacio y sale despacio.
        assert!(ease_in_out(0.1) < 0.1);
        assert!(ease_in_out(0.9) > 0.9);
        // La salida suave arranca rápido.
        assert!(ease_out(0.1) > 0.1);
    }

    #[test]
    fn easing_is_monotonic() {
        let mut prev_a = 0.0;
        let mut prev_b = 0.0;
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            assert!(ease_in_out(t) >= prev_a);
            assert!(ease_out(t) >= prev_b);
            prev_a = ease_in_out(t);
            prev_b = ease_out(t);
        }
    }

    #[test]
    fn fader_travels_in_the_given_time() {
        let mut f = Fader::at(0.0);
        f.set(1.0, 1000, 160);
        assert_eq!(f.value(1000), 0.0);
        assert!(f.is_running(1100));
        let mid = f.value(1080);
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(f.value(1160), 1.0);
        assert!(!f.is_running(1160));
    }

    #[test]
    fn fader_reverses_without_jumping() {
        let mut f = Fader::at(0.0);
        f.set(1.0, 0, 160);
        let at = f.value(80);
        f.set(0.0, 80, 160);
        assert!((f.value(80) - at).abs() < 1e-6);
        assert_eq!(f.value(240), 0.0);
    }

    #[test]
    fn fader_with_zero_duration_is_instant() {
        let mut f = Fader::at(0.0);
        f.set(1.0, 50, 0);
        assert_eq!(f.value(50), 1.0);
        assert!(!f.is_running(50));
    }

    #[test]
    fn restart_begins_from_the_given_value() {
        let mut f = Fader::at(1.0);
        f.restart(0.0, 1.0, 100, 200);
        assert_eq!(f.value(100), 0.0);
        assert_eq!(f.value(300), 1.0);
    }

    #[test]
    fn hover_levels_follow_the_pointer() {
        let mut a = Anim::default();
        a.retarget_hover(Target::Back, 0, true);
        assert_eq!(a.level(Target::Back, 0), 0.0);
        assert!(a.is_running(10));
        assert_eq!(a.level(Target::Back, 200), 1.0);
        assert!(!a.is_running(200));
        a.retarget_hover(Target::Reload, 300, true);
        assert_eq!(a.level(Target::Reload, 460), 1.0);
        assert_eq!(a.level(Target::Back, 460), 0.0);
        // Una vez en cero y quieto, el elemento se olvida.
        a.retarget_hover(Target::None, 600, true);
        a.retarget_hover(Target::None, 800, true);
        assert!(!a.is_running(800));
    }

    #[test]
    fn moving_targets_name_only_what_fades() {
        let mut a = Anim::default();
        a.retarget_hover(Target::Back, 0, true);
        a.retarget_hover(Target::Reload, 300, true);
        // A 350 ms se apaga «atrás» y se enciende «recargar»: solo esos dos se repintan.
        let mut moving = a.moving_targets(350).expect("sin desplazamiento");
        moving.sort_by_key(|t| format!("{t:?}"));
        assert_eq!(moving, vec![Target::Back, Target::Reload]);
        assert_eq!(a.moving_targets(1000), Some(Vec::new()));
        a.retarget_hover(Target::NewTab, 1000, true);
        assert!(
            a.moving_targets(1050)
                .expect("sin desplazamiento")
                .contains(&Target::NewTab)
        );
        // El desplazamiento de las pestañas corre la franja entera.
        a.scroll.set(80.0, 2000, SCROLL_MS);
        assert_eq!(a.moving_targets(2050), None);
    }

    #[test]
    fn hovering_the_close_button_also_lights_the_tab() {
        let mut a = Anim::default();
        a.retarget_hover(Target::TabClose(2), 0, true);
        assert_eq!(a.level(Target::TabClose(2), 500), 1.0);
        assert_eq!(a.level(Target::Tab(2), 500), 1.0);
        assert_eq!(a.level(Target::Tab(1), 500), 0.0);
    }

    #[test]
    fn address_and_nothing_light_nothing() {
        let mut a = Anim::default();
        a.retarget_hover(Target::Address, 0, true);
        a.retarget_hover(Target::None, 0, true);
        assert!(!a.is_running(0));
    }

    #[test]
    fn icon_rotations_follow_hover_in_200_ms() {
        let mut a = Anim::default();
        a.retarget_hover(Target::NewTab, 0, true);
        assert!(a.plus_rotation.is_running(100));
        assert_eq!(a.plus_rotation.value(200), 1.0);
        assert_eq!(a.theme_rotation.value(200), 0.0);
        a.retarget_hover(Target::Theme, 300, true);
        assert_eq!(a.theme_rotation.value(500), 1.0);
        assert_eq!(a.plus_rotation.value(500), 0.0);
    }

    #[test]
    fn disabled_animations_change_instantly() {
        let mut a = Anim::default();
        a.retarget_hover(Target::NewTab, 0, false);
        assert_eq!(a.level(Target::NewTab, 0), 1.0);
        assert_eq!(a.plus_rotation.value(0), 1.0);
        assert!(!a.is_running(0));
    }

    #[test]
    fn spin_makes_one_turn_per_second() {
        assert_eq!(spin_angle(0, true), 0.0);
        assert!((spin_angle(250, true) - 90.0).abs() < 1e-3);
        assert!((spin_angle(500, true) - 180.0).abs() < 1e-3);
        assert_eq!(spin_angle(1000, true), 0.0);
        assert_eq!(spin_angle(1234, false), 0.0);
    }

    #[test]
    fn loading_segment_sweeps_left_to_right() {
        let w = 1000.0;
        let (x0, w0) = loading_segment(w, 0, true);
        assert_eq!((x0, w0), (0.0, 0.0));
        // A mitad de ciclo está completo y centrado.
        let (xm, wm) = loading_segment(w, LOAD_BAR_PERIOD_MS / 2, true);
        assert!((wm - 280.0).abs() < 0.01);
        assert!((xm - 360.0).abs() < 0.01);
        // Nunca se sale de la barra.
        for t in (0..LOAD_BAR_PERIOD_MS).step_by(7) {
            let (x, sw) = loading_segment(w, t, true);
            assert!(x >= 0.0 && x + sw <= w + 0.01);
        }
        // Avanza hacia la derecha.
        let (a, _) = loading_segment(w, 500, true);
        let (b, _) = loading_segment(w, 700, true);
        assert!(b > a);
    }

    #[test]
    fn loading_segment_is_a_fixed_centered_bar_without_animations() {
        let (x, w) = loading_segment(1000.0, 777, false);
        assert!((w - 280.0).abs() < 0.01);
        assert!((x - 360.0).abs() < 0.01);
        assert_eq!(
            loading_segment(1000.0, 0, false),
            loading_segment(1000.0, 5, false)
        );
    }
}

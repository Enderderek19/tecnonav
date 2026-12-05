//! Formato anterior de los ajustes de memoria (`memoria.txt`). Solo se lee una vez, para
//! pasarlo a `ajustes.json` (ver `settings`).
//!
//! Formato: una línea por ajuste, `clave=valor`. Claves: `max_vivas` (pestañas con vista),
//! `suspender_seg` y `descargar_seg` (segundos sin usar). Lo que falte o no sea válido usa el
//! valor por defecto.

use std::{fs, path::Path, time::Duration};

use tn_tabs::MemorySettings;

const FILE_NAME: &str = "memoria.txt";
const MAX_BYTES: u64 = 4096;

const TABS_RANGE: std::ops::RangeInclusive<usize> = 1..=200;
/// Entre 5 segundos y un día.
const SECONDS_RANGE: std::ops::RangeInclusive<u64> = 5..=86_400;

/// Ajustes de `memoria.txt` en `data_root`, o los valores por defecto si no hay archivo.
/// Los rangos válidos son los mismos de `ajustes.json`.
pub fn load(data_root: &Path) -> MemorySettings {
    let path = data_root.join(FILE_NAME);
    let readable = fs::metadata(&path).is_ok_and(|meta| meta.len() <= MAX_BYTES);
    if !readable {
        return MemorySettings::default();
    }
    fs::read_to_string(path).map_or_else(|_| MemorySettings::default(), |text| parse(&text))
}

fn parse(text: &str) -> MemorySettings {
    let mut settings = MemorySettings::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "max_vivas" => {
                if let Some(tabs) = value.parse().ok().filter(|n| TABS_RANGE.contains(n)) {
                    settings.max_live_tabs = tabs;
                }
            }
            "suspender_seg" => {
                if let Some(seconds) = parse_seconds(value) {
                    settings.suspend_after = seconds;
                }
            }
            "descargar_seg" => {
                if let Some(seconds) = parse_seconds(value) {
                    settings.discard_after = seconds;
                }
            }
            _ => {}
        }
    }
    settings
}

fn parse_seconds(value: &str) -> Option<Duration> {
    value
        .parse()
        .ok()
        .filter(|seconds| SECONDS_RANGE.contains(seconds))
        .map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_gives_defaults() {
        assert_eq!(parse(""), MemorySettings::default());
    }

    #[test]
    fn reads_all_three_settings() {
        let settings = parse("max_vivas=3\r\nsuspender_seg = 20\ndescargar_seg=60\n");
        assert_eq!(settings.max_live_tabs, 3);
        assert_eq!(settings.suspend_after, Duration::from_secs(20));
        assert_eq!(settings.discard_after, Duration::from_secs(60));
    }

    #[test]
    fn ignores_unknown_and_invalid_lines() {
        let defaults = MemorySettings::default();
        let settings = parse("otra=1\nmax_vivas=muchas\nsuspender_seg=-4\nsin signo igual\n");
        assert_eq!(settings, defaults);
    }

    #[test]
    fn rejects_values_out_of_range() {
        let defaults = MemorySettings::default();
        let settings = parse("max_vivas=0\nsuspender_seg=1\ndescargar_seg=999999999\n");
        assert_eq!(settings, defaults);
        assert_eq!(parse("max_vivas=201").max_live_tabs, defaults.max_live_tabs);
        assert_eq!(parse("max_vivas=200").max_live_tabs, 200);
    }
}

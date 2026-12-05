//! Registro local a archivo y captura de fallos.
//!
//! Regla del proyecto: los registros no contienen direcciones completas. Todo mensaje
//! pasa por [`redact`] antes de escribirse, aunque quien registra ya haya tenido cuidado.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use log::{LevelFilter, Log, Metadata, Record};

const MAX_LOG_BYTES: u64 = 1024 * 1024;
/// Si la rotación no se puede hacer, el archivo se vacía al pasar de este múltiplo de
/// [`MAX_LOG_BYTES`] (8 MB): por encima del tope de una ejecución, por debajo de crecer sin fin.
const TOTAL_LIMIT_FACTOR: u64 = 8;
/// Tope de lo escrito en una sola ejecución; pasado esto se descarta el resto.
const MAX_RUN_BYTES: u64 = 5 * 1024 * 1024;
const STOP_LINE: &str = "registro detenido: tope de esta ejecución\n";

/// Recorta toda dirección con `://` a esquema y host: quita usuario, ruta, consulta y
/// fragmento. De las direcciones `file://` no deja nada, porque la ruta nombra carpetas
/// del usuario.
pub fn redact(text: &str) -> String {
    let is_scheme_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-');
    let ends_url = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>');

    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(separator) = rest.find("://") {
        let before = &rest[..separator];
        let scheme_start = before
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_scheme_char(c))
            .last()
            .map_or(separator, |(index, _)| index);
        let scheme = &before[scheme_start..];
        let after = &rest[separator + 3..];

        if scheme.is_empty() {
            out.push_str(before);
            out.push_str("://");
            rest = after;
            continue;
        }

        let url_end = after.find(ends_url).unwrap_or(after.len());
        let body = &after[..url_end];
        let authority_end = body.find(['/', '?', '#']).unwrap_or(body.len());
        let authority = &body[..authority_end];
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let is_file = scheme.eq_ignore_ascii_case("file");

        out.push_str(&before[..scheme_start]);
        out.push_str(scheme);
        out.push_str("://");
        if is_file {
            if !body.is_empty() {
                out.push_str("/…");
            }
        } else {
            out.push_str(host);
            if authority_end < body.len() {
                out.push_str("/…");
            }
        }
        rest = &after[url_end..];
    }

    out.push_str(rest);
    out
}

/// Fecha y hora UTC en formato ISO 8601 a partir de segundos desde 1970.
fn format_utc(unix_seconds: u64) -> String {
    let days = unix_seconds / 86_400;
    let second_of_day = unix_seconds % 86_400;

    // Días a fecha civil, algoritmo de Howard Hinnant (`civil_from_days`).
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second_of_day / 3_600,
        second_of_day % 3_600 / 60,
        second_of_day % 60
    )
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

struct Sink {
    file: File,
    written: u64,
}

impl Sink {
    /// Escribe una línea completa; pasado el tope deja una línea final y descarta el resto.
    fn write_line(&mut self, line: &str, limit: u64) {
        if self.written >= limit {
            return;
        }
        let bytes = if self.written + line.len() as u64 > limit {
            STOP_LINE
        } else {
            line
        };
        let _ = self.file.write_all(bytes.as_bytes());
        // Tras la línea final `written` queda al tope y todo lo demás se descarta.
        self.written = if std::ptr::eq(bytes, STOP_LINE) {
            limit
        } else {
            self.written + line.len() as u64
        };
    }
}

struct FileLogger {
    file: Mutex<Sink>,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} {:<5} {}: {}\n",
            format_utc(unix_now()),
            record.level(),
            record.target(),
            redact(&record.args().to_string())
        );
        if let Ok(mut sink) = self.file.lock() {
            sink.write_line(&line, MAX_RUN_BYTES);
        }
    }

    fn flush(&self) {
        if let Ok(mut sink) = self.file.lock() {
            let _ = sink.file.flush();
        }
    }
}

/// Abre el registro `<stem>.log` en `dir` (cada ventana escribe el suyo). Si el archivo pasó de
/// 1 MB, lo guarda como `<stem>.anterior.log` y empieza otro.
pub fn init(dir: &Path, stem: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{stem}.log"));
    // Si la rotación falla se sigue en el mismo archivo y se deja un aviso.
    let rotation_failed = fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES)
        && fs::rename(&path, dir.join(format!("{stem}.anterior.log"))).is_err();
    // Con la rotación fallando siempre, el archivo crecería sin techo entre ejecuciones: pasado
    // el tope total se empieza de cero.
    let truncate = rotation_failed
        && fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES * TOTAL_LIMIT_FACTOR);
    let file = if truncate {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)?
    } else {
        OpenOptions::new().create(true).append(true).open(path)?
    };
    let logger = FileLogger {
        file: Mutex::new(Sink { file, written: 0 }),
    };
    log::set_boxed_logger(Box::new(logger)).map_err(io::Error::other)?;
    log::set_max_level(LevelFilter::Info);
    if rotation_failed {
        log::warn!("no se pudo rotar el registro; se sigue en el archivo actual");
    }
    Ok(())
}

/// Ante un pánico, deja el lugar y el mensaje (ya recortado) en el registro y en un
/// archivo `fallo-<segundos>.txt` dentro de `dir`. No envía nada fuera del equipo.
pub fn install_panic_hook(dir: PathBuf) {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let location = info.location().map_or_else(
            || String::from("lugar desconocido"),
            |place| format!("{}:{}", place.file(), place.line()),
        );
        let message = info.payload_as_str().unwrap_or("sin mensaje");
        let report = redact(&format!("pánico en {location}: {message}"));

        log::error!("{report}");
        log::logger().flush();
        let _ = fs::write(dir.join(format!("fallo-{}.txt", unix_now())), &report);

        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_without_addresses() {
        assert_eq!(redact("ventana lista"), "ventana lista");
        assert_eq!(redact(""), "");
    }

    #[test]
    fn keeps_scheme_and_host_only() {
        assert_eq!(
            redact("navegando a https://banco.example.com/cuenta/123?token=abc#saldo listo"),
            "navegando a https://banco.example.com/… listo"
        );
    }

    #[test]
    fn keeps_a_bare_host_unchanged() {
        assert_eq!(redact("https://example.com"), "https://example.com");
        assert_eq!(
            redact("http://example.com:8080/x"),
            "http://example.com:8080/…"
        );
    }

    #[test]
    fn drops_user_and_password() {
        assert_eq!(
            redact("https://ana:secreto@example.com/privado"),
            "https://example.com/…"
        );
    }

    #[test]
    fn drops_query_right_after_host() {
        assert_eq!(
            redact("https://example.com?q=busqueda"),
            "https://example.com/…"
        );
    }

    #[test]
    fn drops_local_paths_entirely() {
        assert_eq!(
            redact("abriendo file:///C:/Users/ana/Documents/nota.html"),
            "abriendo file:///…"
        );
    }

    #[test]
    fn redacts_every_address_in_a_message() {
        assert_eq!(
            redact("de https://a.example/x a \"https://b.example/y?z=1\""),
            "de https://a.example/… a \"https://b.example/…\""
        );
    }

    #[test]
    fn handles_a_separator_without_scheme() {
        assert_eq!(redact(":// suelto"), ":// suelto");
    }

    #[test]
    fn handles_non_ascii_text_around_addresses() {
        assert_eq!(
            redact("página «https://example.com/ñandú» abierta"),
            "página «https://example.com/… abierta"
        );
    }

    #[test]
    fn sink_stops_at_the_run_limit_with_a_final_line() {
        let dir = std::env::temp_dir().join(format!("tn-log-test-{}", unix_now()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.log");
        let file = File::create(&path).unwrap();
        let mut sink = Sink { file, written: 0 };
        sink.write_line("0123456789\n", 30);
        sink.write_line("0123456789\n", 30);
        sink.write_line("0123456789\n", 30);
        sink.write_line("descartada\n", 30);
        let text = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(text.starts_with("0123456789\n0123456789\n"));
        assert!(text.ends_with(STOP_LINE));
        assert_eq!(text.matches("registro detenido").count(), 1);
        assert!(!text.contains("descartada"));
    }

    #[test]
    fn formats_known_instants() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    }
}

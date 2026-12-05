//! Ventana privada con Tor (1.14.0): la ventana privada de siempre, con su tráfico por la red
//! Tor para que los sitios no vean la IP de la persona.
//!
//! - `tor.exe` y `lyrebird.exe` vienen del Tor Expert Bundle oficial, sin cambios, en la
//!   carpeta `tor` junto a `tecnonav.exe` (los deja ahí `scripts\traer-tor.ps1` al empaquetar).
//! - Siempre entra por los puentes oficiales del paquete (obfs4 y snowflake): así conecta
//!   también en redes que bloquean los relés de Tor, como la de la oficina.
//! - Tor guarda su estado en `tor` dentro de la carpeta temporal de la ventana privada, que se
//!   borra al cerrar. Si TECNO NAV se cae, Tor se apaga solo (`__OwningControllerProcess`).
//! - El motor sale por el puerto SOCKS de Tor (`--proxy-server`, su única bandera), que
//!   resuelve los nombres del otro lado. El puerto lo elige Tor y lo anuncia al abrirlo: nadie
//!   más lo puede tomar entre medio.
//! - Lo que el proxy no cubre va en las preferencias con que nace el motor
//!   ([`seed_engine_prefs`]), como en Brave: WebRTC sin UDP fuera del proxy, sin predicción de
//!   red y sin DNS seguro (su sonda salía directo a 8.8.8.8). La bandera
//!   `--force-webrtc-ip-handling-policy` no sirve en WebView2: no llega a los procesos de las
//!   páginas. Medido el 2026-12-02 con NetLog: ninguna consulta DNS local y ninguna conexión
//!   fuera del proxy salvo a 127.0.0.1.
//! - Si Tor se detiene con la ventana abierta, la ventana se cierra y lo avisa: sin Tor no se
//!   navega en ella.
//!
//! Un hilo lee lo que escribe Tor (bloqueado en la lectura, sin sondeo) hasta que Tor termina,
//! y avisa a la ventana del avance de la conexión. Nada de lo que escribe Tor va al registro:
//! puede llevar direcciones de puentes.

use std::{
    fs,
    io::{self, BufRead, BufReader, Read},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
    time::Duration,
};

/// Carpeta de Tor junto a `tecnonav.exe` y, dentro de la carpeta privada, la de su estado.
const DIR: &str = "tor";
const TOR_EXE: &str = "tor.exe";
const TRANSPORT_EXE: &str = "lyrebird.exe";
const BRIDGES_FILE: &str = "puentes.txt";
/// Topes al leer la lista de puentes: es un archivo del paquete, pero no se confía a ciegas.
const MAX_BRIDGES_FILE: u64 = 64 * 1024;
const MAX_BRIDGE_LINE: usize = 1024;
const MAX_BRIDGES: usize = 32;
/// Sin consola para `tor.exe`.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Cuánto se espera a que Tor diga en qué puerto quedó su SOCKS (suele tardar menos de 1 s).
const PORT_WAIT: Duration = Duration::from_secs(20);

/// Cómo va la conexión a la red Tor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorStatus {
    /// Conectando; porcentaje que informa Tor.
    Connecting(u8),
    /// Lista para navegar.
    Ready,
    /// Tor terminó (no arrancó o se cayó): las páginas no cargan en esta ventana.
    Failed,
}

impl TorStatus {
    /// Lo que dice el botón de la barra en la ventana con Tor.
    pub fn label(self) -> String {
        match self {
            Self::Connecting(percent) => format!("Tor {percent} %"),
            Self::Ready => "Tor".to_owned(),
            Self::Failed => "Tor sin conexión".to_owned(),
        }
    }
}

/// Tor en marcha para una ventana privada. Al soltarlo, Tor se apaga.
pub struct TorProcess {
    child: Child,
    reader: Option<JoinHandle<()>>,
}

impl TorProcess {
    /// ¿Tor terminó solo (se cayó o lo cerraron desde afuera) antes de que la ventana lo apagara?
    pub fn stopped_by_itself(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for TorProcess {
    fn drop(&mut self) {
        // Puede haber terminado ya; matar un proceso terminado solo devuelve un error.
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Tor arrancado: el proceso, su puerto SOCKS y los avisos de avance.
pub struct Started {
    pub process: TorProcess,
    pub port: u16,
    pub events: Receiver<TorStatus>,
}

/// Arranca Tor con su estado en `data_dir` (la carpeta temporal de la ventana privada).
pub fn start(data_dir: &Path) -> io::Result<Started> {
    let bundle = bundle_dir()?;
    let bridges = read_bridges(&bundle.join(BRIDGES_FILE))?;
    if bridges.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sin puentes válidos",
        ));
    }
    let state = data_dir.join(DIR);
    fs::create_dir_all(&state)?;
    let torrc = state.join("torrc");
    fs::write(&torrc, torrc_text(std::process::id(), &bridges))?;
    // Sin archivo de valores por omisión del equipo: solo cuenta el de arriba.
    let defaults = state.join("torrc-defaults");
    fs::write(&defaults, "")?;
    let mut child = Command::new(bundle.join(TOR_EXE))
        // `lyrebird.exe` se nombra sin ruta en el torrc: la carpeta de Tor puede tener
        // espacios ("TECNO NAV"), que la línea de transporte no admite.
        .current_dir(&bundle)
        .arg("--defaults-torrc")
        .arg(&defaults)
        .arg("-f")
        .arg(&torrc)
        .arg("--DataDirectory")
        .arg(&state)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let Some(output) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other("Tor sin salida"));
    };
    let (sender, events) = mpsc::channel();
    let (port_sender, port_receiver) = mpsc::channel();
    let reader = std::thread::Builder::new()
        .name("tor".to_owned())
        .spawn(move || watch(output, &sender, Some(port_sender)));
    let reader = match reader {
        Ok(reader) => reader,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };
    let mut process = TorProcess {
        child,
        reader: Some(reader),
    };
    // El puerto lo elige Tor y lo dice al abrirlo: así nadie más lo puede tomar entre medio.
    // Si no lo dice a tiempo, se apaga (al soltar `process`) y la ventana no abre.
    let port = match port_receiver.recv_timeout(PORT_WAIT) {
        Ok(port) => port,
        Err(_) => {
            let ended = process.stopped_by_itself();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                if ended {
                    "Tor terminó sin abrir su puerto"
                } else {
                    "Tor no abrió su puerto a tiempo"
                },
            ));
        }
    };
    log::info!("tor: arrancó");
    Ok(Started {
        process,
        port,
        events,
    })
}

/// Bandera del motor de la ventana con Tor (aprobada por el dueño, PUERTA Bandera).
pub fn engine_args(port: u16) -> String {
    format!("--proxy-server=socks5://127.0.0.1:{port}")
}

/// Preferencias con que nace el perfil del motor de la ventana con Tor: WebRTC solo por el
/// proxy, sin UDP directo ni candidatos locales (así el sitio no ve la IP por STUN), y sin
/// predicción de red (nada de resolver nombres ni preconectar por adelantado fuera del proxy),
/// como en la ventana con Tor de Brave.
const ENGINE_PREFS: &str = r#"{"net":{"network_prediction_options":2},"webrtc":{"ip_handling_policy":"disable_non_proxied_udp"}}"#;

/// Preferencias del motor entero (`Local State`): sin DNS seguro. Con él encendido, el motor
/// sondea su servidor DoH (dns.google) por fuera del proxy: consulta DNS al router y conexión
/// directa a 8.8.8.8 (medido con NetLog el 2026-12-02). Los nombres de los sitios no se
/// resuelven aquí: los resuelve Tor.
const ENGINE_LOCAL_STATE: &str = r#"{"dns_over_https":{"mode":"off"}}"#;

/// Escribe las preferencias del motor en `webview_dir` (la `UserDataFolder` de WebView2) antes
/// de que arranque; el motor las lee y completa los archivos. La carpeta es nueva (ventana
/// privada), así que no pisa nada.
pub fn seed_engine_prefs(webview_dir: &Path) -> io::Result<()> {
    let engine = webview_dir.join("EBWebView");
    let profile = engine.join("Default");
    fs::create_dir_all(&profile)?;
    fs::write(engine.join("Local State"), ENGINE_LOCAL_STATE)?;
    fs::write(profile.join("Preferences"), ENGINE_PREFS)
}

/// Variables de entorno de WebView2 que reemplazan los argumentos del motor (con ellos, el
/// proxy) o su carpeta de datos (con ella, las preferencias de [`seed_engine_prefs`]).
const ENGINE_OVERRIDES: [&str; 2] = [
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_USER_DATA_FOLDER",
];

/// ¿Hay en el entorno alguna variable de WebView2 que deje a la ventana con Tor sin su proxy o
/// sin sus preferencias? Con alguna puesta, la ventana no se abre.
pub fn engine_overridden() -> bool {
    overridden_by(|name| std::env::var_os(name))
}

fn overridden_by(get: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    ENGINE_OVERRIDES
        .iter()
        .any(|name| get(name).is_some_and(|value| !value.is_empty()))
}

/// Carpeta de Tor junto al ejecutable, con lo que hace falta para arrancar.
fn bundle_dir() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "sin carpeta del programa"))?
        .join(DIR);
    for file in [TOR_EXE, TRANSPORT_EXE, BRIDGES_FILE] {
        if !dir.join(file).is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Tor no está en esta instalación",
            ));
        }
    }
    Ok(dir)
}

/// Lee la lista de puentes y se queda con las líneas válidas.
fn read_bridges(path: &Path) -> io::Result<Vec<String>> {
    if fs::metadata(path)?.len() > MAX_BRIDGES_FILE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "lista de puentes demasiado grande",
        ));
    }
    Ok(parse_bridges(&fs::read_to_string(path)?))
}

/// Líneas de puente válidas de `text`, hasta [`MAX_BRIDGES`].
fn parse_bridges(text: &str) -> Vec<String> {
    let mut bridges = Vec::new();
    let mut dropped = 0usize;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if valid_bridge(line) && bridges.len() < MAX_BRIDGES {
            bridges.push(line.to_owned());
        } else {
            dropped += 1;
        }
    }
    if dropped > 0 {
        log::warn!("tor: {dropped} líneas de puentes descartadas");
    }
    bridges
}

/// ¿Es una línea de puente que se puede poner en el torrc sin cambiar nada más? Solo obfs4 y
/// snowflake (los transportes de `lyrebird.exe`), en ASCII imprimible y sin lo que el torrc
/// trata aparte (comentarios, comillas, escapes).
fn valid_bridge(line: &str) -> bool {
    line.len() <= MAX_BRIDGE_LINE
        && (line.starts_with("obfs4 ") || line.starts_with("snowflake "))
        && line
            .bytes()
            .all(|b| (0x20..=0x7E).contains(&b) && !matches!(b, b'#' | b'"' | b'\\'))
}

/// El torrc de la ventana: solo cliente, SOCKS en un puerto local que elige Tor, apagado si
/// muere el proceso `owner` y siempre por los puentes.
fn torrc_text(owner: u32, bridges: &[String]) -> String {
    let mut text = format!(
        "# TECNO NAV, ventana privada con Tor. Se escribe al abrirla y se borra al cerrarla.\n\
         SocksPort 127.0.0.1:auto\n\
         ClientOnly 1\n\
         AvoidDiskWrites 1\n\
         Log notice stdout\n\
         __OwningControllerProcess {owner}\n\
         UseBridges 1\n\
         ClientTransportPlugin obfs4,snowflake exec {TRANSPORT_EXE}\n"
    );
    for bridge in bridges {
        text.push_str("Bridge ");
        text.push_str(bridge);
        text.push('\n');
    }
    text
}

/// Porcentaje de una línea «Bootstrapped NN% (…)» de Tor.
fn bootstrap_percent(line: &str) -> Option<u8> {
    const MARK: &str = "Bootstrapped ";
    let rest = &line[line.find(MARK)? + MARK.len()..];
    let (digits, _) = rest.split_once('%')?;
    let percent: u8 = digits.parse().ok()?;
    (percent <= 100).then_some(percent)
}

/// Puerto de una línea «Opened Socks listener connection (ready) on 127.0.0.1:NNNN» de Tor.
/// Solo vale en 127.0.0.1.
fn socks_port(line: &str) -> Option<u16> {
    const MARK: &str = " on 127.0.0.1:";
    if !line.contains("Opened Socks listener") {
        return None;
    }
    let rest = &line[line.find(MARK)? + MARK.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let port: u16 = rest[..end].parse().ok()?;
    (port != 0).then_some(port)
}

/// Lee la salida de Tor hasta que termina: entrega por `port` el puerto SOCKS en cuanto Tor lo
/// abre y avisa de cada cambio de estado.
fn watch(output: impl Read, sender: &Sender<TorStatus>, mut port: Option<Sender<u16>>) {
    let mut reader = BufReader::new(output);
    let mut line = Vec::new();
    let mut last = None;
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        if port.is_some()
            && let Some(number) = socks_port(&text)
            && let Some(tx) = port.take()
        {
            let _ = tx.send(number);
            continue;
        }
        let Some(percent) = bootstrap_percent(&text) else {
            continue;
        };
        let status = if percent >= 100 {
            TorStatus::Ready
        } else {
            TorStatus::Connecting(percent)
        };
        if last != Some(status) {
            last = Some(status);
            if status == TorStatus::Ready {
                log::info!("tor: conectado");
            }
            // Sin ventana que escuche, se sigue leyendo: Tor se trabaría con la salida llena.
            let _ = sender.send(status);
            tn_shell::wake_any();
        }
    }
    log::info!("tor: terminó");
    let _ = sender.send(TorStatus::Failed);
    tn_shell::wake_any();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_bootstrap_percent() {
        assert_eq!(
            bootstrap_percent(
                "Dec 02 22:40:01.000 [notice] Bootstrapped 45% (requesting_descriptors): Asking"
            ),
            Some(45)
        );
        assert_eq!(
            bootstrap_percent("[notice] Bootstrapped 100% (done): Done"),
            Some(100)
        );
        for line in [
            "[notice] Opening Socks listener on 127.0.0.1:9050",
            "[notice] Bootstrapped 45 (x)",
            "[notice] Bootstrapped 450% (x)",
            "[notice] Bootstrapped % (x)",
            "[notice] Bootstrapped -1% (x)",
        ] {
            assert_eq!(bootstrap_percent(line), None, "{line}");
        }
    }

    #[test]
    fn reads_the_socks_port_only_on_localhost() {
        assert_eq!(
            socks_port(
                "Dec 02 23:40:01.000 [notice] Opened Socks listener connection (ready) on \
                 127.0.0.1:53211"
            ),
            Some(53211)
        );
        assert_eq!(
            socks_port("[notice] Opened Socks listener on 127.0.0.1:9050"),
            Some(9050)
        );
        for line in [
            "[notice] Opened Socks listener connection (ready) on 0.0.0.0:9050",
            "[notice] Opened Socks listener connection (ready) on 127.0.0.1:0",
            "[notice] Opened Socks listener connection (ready) on 127.0.0.1:99999",
            "[notice] Opened DNS listener connection (ready) on 127.0.0.1:53",
            "[notice] Bootstrapped 5% (conn)",
        ] {
            assert_eq!(socks_port(line), None, "{line}");
        }
    }

    #[test]
    fn only_clean_obfs4_and_snowflake_lines_are_bridges() {
        let text = "obfs4 192.0.2.1:443 ABCDEF cert=xyz iat-mode=0\n\n\
                    snowflake 192.0.2.3:80 2B28 url=https://a.example/ ice=stun:b.example:3478\n\
                    meek_lite 192.0.2.5:80 url=https://c.example/\n\
                    obfs4 192.0.2.6:443 X # comentario\n\
                    obfs4 192.0.2.7:443 X \"comillas\"\n\
                    obfs4 192.0.2.8:443 X\\y\n\
                    obfs4 192.0.2.9:443 ñ\n";
        let bridges = parse_bridges(text);
        assert_eq!(bridges.len(), 2, "{bridges:?}");
        assert!(bridges[0].starts_with("obfs4 192.0.2.1"));
        assert!(bridges[1].starts_with("snowflake "));
        assert!(!valid_bridge(&format!(
            "obfs4 {}",
            "a".repeat(MAX_BRIDGE_LINE)
        )));
        assert_eq!(
            parse_bridges(&"obfs4 a\n".repeat(MAX_BRIDGES + 5)).len(),
            MAX_BRIDGES
        );
    }

    #[test]
    fn the_torrc_is_client_only_through_bridges() {
        let text = torrc_text(42, &["obfs4 192.0.2.1:443 AB cert=x".to_owned()]);
        assert!(text.contains("\nSocksPort 127.0.0.1:auto\n"));
        assert!(text.contains("\nClientOnly 1\n"));
        assert!(text.contains("\n__OwningControllerProcess 42\n"));
        assert!(text.contains("\nUseBridges 1\n"));
        assert!(text.contains("\nClientTransportPlugin obfs4,snowflake exec lyrebird.exe\n"));
        assert!(text.ends_with("\nBridge obfs4 192.0.2.1:443 AB cert=x\n"));
        // Nada de puertos de control ni de relé.
        assert!(!text.contains("ControlPort"));
        assert!(!text.contains("ORPort"));
    }

    #[test]
    fn engine_args_send_everything_through_tor() {
        let args = engine_args(9150);
        assert_eq!(
            args.split_whitespace().collect::<Vec<_>>(),
            ["--proxy-server=socks5://127.0.0.1:9150"]
        );
    }

    #[test]
    fn the_engine_profile_keeps_webrtc_behind_the_proxy() {
        let dir = std::env::temp_dir().join(format!("tn-tor-prefs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        seed_engine_prefs(&dir).expect("escribe");
        let text = fs::read_to_string(dir.join("EBWebView").join("Default").join("Preferences"))
            .expect("lee");
        let prefs: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(
            prefs["webrtc"]["ip_handling_policy"],
            "disable_non_proxied_udp"
        );
        assert_eq!(prefs["net"]["network_prediction_options"], 2);
        let text = fs::read_to_string(dir.join("EBWebView").join("Local State")).expect("lee");
        let state: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(state["dns_over_https"]["mode"], "off");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn webview2_variables_that_change_the_engine_stop_the_window() {
        assert!(!overridden_by(|_| None));
        assert!(!overridden_by(|_| Some("".into())));
        assert!(overridden_by(|name| {
            (name == "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").then(|| "--no-proxy-server".into())
        }));
        assert!(overridden_by(|name| {
            (name == "WEBVIEW2_USER_DATA_FOLDER").then(|| "C:\\otra".into())
        }));
        assert!(!overridden_by(|name| {
            (name == "WEBVIEW2_RELEASE_CHANNEL_PREFERENCE").then(|| "1".into())
        }));
    }

    #[test]
    fn the_label_says_how_it_goes() {
        assert_eq!(TorStatus::Connecting(45).label(), "Tor 45 %");
        assert_eq!(TorStatus::Ready.label(), "Tor");
        assert_eq!(TorStatus::Failed.label(), "Tor sin conexión");
    }

    #[test]
    fn watch_reports_progress_then_the_end() {
        let output = "a\n[notice] Opened Socks listener connection (ready) on 127.0.0.1:40001\n\
                      [notice] Bootstrapped 5% (conn)\n[notice] Bootstrapped 5% (conn)\n\
                      [notice] Opened Socks listener connection (ready) on 127.0.0.1:40002\n\
                      [notice] Bootstrapped 100% (done): Done\n";
        let (sender, events) = mpsc::channel();
        let (port_sender, port) = mpsc::channel();
        watch(output.as_bytes(), &sender, Some(port_sender));
        // Solo el primero: el puerto no cambia una vez entregado.
        assert_eq!(port.try_iter().collect::<Vec<_>>(), [40001]);
        let seen: Vec<_> = events.try_iter().collect();
        assert_eq!(
            seen,
            [
                TorStatus::Connecting(5),
                TorStatus::Ready,
                TorStatus::Failed
            ]
        );
    }
}

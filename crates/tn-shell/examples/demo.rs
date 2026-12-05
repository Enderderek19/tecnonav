//! Demostración de la interfaz: pestañas ficticias y eventos impresos por stdout.
//!
//! Uso: `demo [muchas] [cargando] [nocturno] [cortina] [tick] [selector]`, en cualquier orden.
//!
//! - `muchas`: treinta pestañas, con la número 25 activa (para ver el desplazamiento).
//! - `cargando`: una pestaña y la barra de carga en estado de carga.
//! - `nocturno`: arranca en tema nocturno.
//! - `cortina`: un segundo después de arrancar dispara un cambio de tema animado.
//! - `tick`: pide un `ShellEvent::Tick` a 1,5 segundos de arrancar.
//! - `selector`: arranca con el selector de persona (la clave de las personas con candado es
//!   `demo`; otra muestra un error bajo el campo).
//!
//! Íconos de sitio: la mayoría llevan un PNG de 32 x 32 generado aquí mismo. La pestaña 3
//! lleva el símbolo de la marca (1343 px: pasa de 512 y debe quedar sin ícono), la 4 lleva
//! bytes que no son una imagen (también sin ícono) y la 5 no tiene ícono.

use std::{cell::RefCell, rc::Rc, thread, time::Duration};

use tn_shell::{
    PersonaCard, ShellEvent, TabAudio, TabItem, Theme, Window, enable_dpi_awareness,
    run_message_loop,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

/// Símbolo de la marca: mide 1343 px, así que el navegador debe rechazarlo como ícono.
const OVERSIZED: &[u8] = include_bytes!("../../../assets/brand/simbolo_color_transparente.png");

/// Registro mínimo a stdout: deja ver la medición que anota la cortina (`cortina: N cuadros...`).
struct StdoutLog;

impl log::Log for StdoutLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            println!("{}", record.args());
        }
    }

    fn flush(&self) {}
}

struct Demo {
    tabs: Vec<TabItem>,
    active: Option<u64>,
    next_id: u64,
}

fn tab(id: u64, title: &str, loading: bool, icon: Option<Rc<[u8]>>) -> TabItem {
    TabItem {
        id,
        title: title.to_owned(),
        loading,
        icon,
        audio: Default::default(),
        pinned: false,
        group: None,
    }
}

fn opposite(theme: Theme) -> Theme {
    match theme {
        Theme::Light => Theme::Dark,
        Theme::Dark => Theme::Light,
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// PNG de `size` x `size`: cuadrado redondeado del color dado con un círculo blanco al centro.
/// Se escribe sin comprimir (bloques `stored` de zlib) para no depender de ninguna biblioteca.
fn make_icon(color: u32, size: u32) -> Rc<[u8]> {
    let mut raw = Vec::with_capacity((size * (size * 4 + 1)) as usize);
    let c = size as f32 / 2.0;
    for y in 0..size {
        raw.push(0); // filtro: ninguno
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let in_square = dx.abs() < c - 1.0 && dy.abs() < c - 1.0;
            let corner = (dx.abs() - (c - 7.0))
                .max(0.0)
                .hypot((dy.abs() - (c - 7.0)).max(0.0));
            let inside = in_square && corner < 6.0;
            let dot = dx.hypot(dy) < size as f32 * 0.2;
            let px: [u8; 4] = if !inside {
                [0, 0, 0, 0]
            } else if dot {
                [255, 255, 255, 255]
            } else {
                [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]
            };
            raw.extend_from_slice(&px);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::new();
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA
    png_chunk(&mut png, b"IHDR", &header);
    png_chunk(&mut png, b"IDAT", &z);
    png_chunk(&mut png, b"IEND", &[]);
    Rc::from(png)
}

fn main() -> tn_shell::Result<()> {
    enable_dpi_awareness();
    if log::set_logger(&StdoutLog).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let loading = has("cargando");

    let teal = make_icon(0x1E7A80, 32);
    let navy = make_icon(0x16365F, 32);
    let oversized: Rc<[u8]> = Rc::from(OVERSIZED);
    let garbage: Rc<[u8]> = Rc::from(&b"esto no es una imagen"[..]);

    let mut tabs = vec![
        tab(
            1,
            "TECNOSOFTT · Tecnología & Software",
            false,
            Some(teal.clone()),
        ),
        tab(2, "Bandeja de entrada", loading, Some(navy.clone())),
        tab(3, "Reporte de turnos · octubre", false, Some(oversized)),
        tab(4, "Documentación de Rust", false, Some(garbage)),
        tab(5, "Sin ícono", false, None),
    ];
    // Una pestaña que suena y una silenciada, para ver la bocina.
    tabs[0].audio = TabAudio::Playing;
    tabs[2].audio = TabAudio::Muted;
    let mut active = 2;
    if has("muchas") {
        for id in 6..=30 {
            let icon = if id % 3 == 0 {
                None
            } else if id % 2 == 0 {
                Some(teal.clone())
            } else {
                Some(navy.clone())
            };
            tabs.push(tab(
                id,
                &format!("Documento de trabajo número {id}"),
                false,
                icon,
            ));
        }
        active = 25;
    }
    let next_id = tabs.len() as u64 + 1;

    let window = Rc::new(Window::create("TECNO NAV · demostración")?);
    window.set_tabs(&tabs, Some(active));
    window.set_address("https://tecnosoftt.com/productos");
    window.set_navigation_state(true, false, loading);
    if has("nocturno") {
        window.set_theme(Theme::Dark, false);
    }
    let demo = Rc::new(RefCell::new(Demo {
        tabs,
        active: Some(active),
        next_id,
    }));

    let weak = Rc::downgrade(&window);
    window.set_event_handler(move |event| {
        println!("{event:?}");
        let Some(window) = weak.upgrade() else { return };
        let mut demo = demo.borrow_mut();
        match event {
            ShellEvent::TabSelected(id) => demo.active = Some(id),
            ShellEvent::TabMuteToggled(id) => {
                if let Some(tab) = demo.tabs.iter_mut().find(|t| t.id == id) {
                    tab.audio = match tab.audio {
                        TabAudio::Muted => TabAudio::Playing,
                        _ => TabAudio::Muted,
                    };
                }
            }
            ShellEvent::TabCloseRequested(id) => {
                if let Some(pos) = demo.tabs.iter().position(|t| t.id == id) {
                    demo.tabs.remove(pos);
                    if demo.active == Some(id) {
                        let pos = pos.min(demo.tabs.len().saturating_sub(1));
                        demo.active = demo.tabs.get(pos).map(|t| t.id);
                    }
                }
            }
            ShellEvent::NewTabRequested => {
                let id = demo.next_id;
                demo.next_id += 1;
                demo.tabs.push(tab(id, "Nueva pestaña", false, None));
                demo.active = Some(id);
                window.focus_address();
            }
            ShellEvent::AddressSubmitted(text) => window.set_address(&text),
            ShellEvent::ThemeToggleRequested => {
                window.set_theme(opposite(window.theme()), true);
                return;
            }
            ShellEvent::PersonaChosen { index, password } => {
                // El `Debug` del evento ya oculta la clave.
                match password {
                    Some(password) if password.expose() != "demo" => {
                        window.set_persona_gate_message(Some("La clave no es correcta."));
                    }
                    _ => {
                        println!("elegida la persona {index}");
                        window.hide_persona_gate();
                    }
                }
                return;
            }
            // El mensaje `Wake` lo manda el hilo de `cortina` un segundo después de arrancar.
            ShellEvent::Wake => {
                window.set_theme(opposite(window.theme()), true);
                return;
            }
            _ => return,
        }
        window.set_tabs(&demo.tabs, demo.active);
    });
    window.set_key_handler(|key| {
        println!("{key:?}");
        false
    });

    if has("tick") {
        window.schedule_tick(Duration::from_millis(1500));
    }

    if has("cortina") {
        // `PostMessageW` se puede llamar desde cualquier hilo. `WM_APP + 1` es el mensaje con
        // el que `Window::wake` pide el evento `Wake`.
        let hwnd = window.handle().0 as isize;
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(1));
            let hwnd = windows::Win32::Foundation::HWND(hwnd as *mut _);
            // SAFETY: mensaje sin punteros a una ventana que sigue viva mientras corre el bucle.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_APP + 1, WPARAM(0), LPARAM(0)) };
        });
    }

    if has("selector") {
        let card = |name: &str, color: u32, locked: bool| PersonaCard {
            name: name.to_owned(),
            color,
            avatar: tn_shell::avatar_seed(name),
            locked,
        };
        window.show_persona_gate(vec![
            card("Ana", 0x1E7A80, false),
            card("Luis", 0x16365F, true),
            card("María del Carmen Fernández", 0xAB2A26, true),
            card("Óscar", 0x59C7CF, false),
        ]);
    }

    window.show();
    std::process::exit(run_message_loop());
}

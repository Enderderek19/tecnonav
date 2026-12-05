//! SPIKE G16 (prueba, no es parte del producto): ¿el oscurecido propio del motor
//! (`WebView::set_night`) sirve para ver en modo nocturno las páginas que no lo
//! traen?
//!
//! 1. Página clara con imagen, tabla, formulario y marco de otro origen.
//! 2. Página con modo nocturno propio (`color-scheme`): no se debe procesar dos veces.
//! 3. ¿Sigue puesto al navegar a otro origen? ¿Se quita sin recargar?
//!
//! Ventana fuera de la pantalla y sin activar. Datos en `D:\TECNONAV-BUILD\datos-prueba\g16`.
//! Uso: `cargo run -p tn-webview --example spike_oscuro`.

use std::{
    cell::RefCell,
    error::Error,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    thread,
};

use tn_webview::{Environment, WebView, WebViewEvent};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
            RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage, WM_DESTROY,
            WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};

const PORT: u16 = 18_482;
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g16";

const CLARA: &str = r##"<!doctype html><title>clara</title><style>body{font:16px sans-serif;margin:24px;background:#fff;color:#222}
table{border-collapse:collapse}td{border:1px solid #ccc;padding:6px}.caja{background:#eef4fb;border:1px solid #bcd;padding:12px;margin:12px 0}</style>
<h1>Pagina clara</h1><p>Texto con un <a href="#">enlace</a> y <b>negrita</b>.</p><div class="caja">Caja azul clara</div>
<table><tr><td>Uno</td><td>Dos</td></tr></table><p><input value="campo"> <button>Boton</button> <select><option>Lista</option></select></p>
<svg width="120" height="80"><rect width="120" height="80" fill="#e33"/><circle cx="60" cy="40" r="30" fill="#fff"/></svg>
<img width="120" height="80" src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='120' height='80'%3E%3Crect width='120' height='80' fill='%23ffd54a'/%3E%3C/svg%3E">
<iframe src="http://127.0.0.1:18482/marco" width="300" height="80"></iframe>
<p id=q></p><script>q.textContent='prefers dark: '+matchMedia('(prefers-color-scheme: dark)').matches</script>"##;
const MARCO: &str =
    r##"<!doctype html><body style="background:#fff;color:#000">marco de otro origen</body>"##;
const ANIDADO: &str = r##"<!doctype html><body style="background:#fff;color:#000">marco con otro dentro<br><iframe src="http://localhost:18482/hoja" width="200" height="50"></iframe></body>"##;
const HOJA: &str =
    r##"<!doctype html><body style="background:#fff;color:#000">marco hondo</body>"##;
const SINFONDO: &str = r##"<!doctype html><title>sin fondo</title><h1>Sin fondo propio</h1><p>Texto de fabrica</p><iframe src="http://127.0.0.1:18482/anidado" width="300" height="120"></iframe>
<p style="background:#000;color:#fff">negro sobre claro</p><img alt="" width=60 height=60 src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='60' height='60'%3E%3Cpath d='M5 5h50v50z' fill='%23000'/%3E%3C/svg%3E">
<p id=q></p><script>q.textContent='prefers dark: '+matchMedia('(prefers-color-scheme: dark)').matches</script>"##;
const PROPIA: &str = r##"<!doctype html><title>propia</title><meta name="color-scheme" content="light dark"><style>
body{font:16px sans-serif;margin:24px;background:#fff;color:#222}@media(prefers-color-scheme:dark){body{background:#10243a;color:#ffe9a8}}</style>
<h1>Pagina con modo propio</h1><p>Fondo azul noche y texto crema si usa el suyo.</p>"##;
const MEDIA: &str = r##"<!doctype html><title>media</title><style>
body{font:16px sans-serif;margin:24px;background:#fff;color:#222}@media(prefers-color-scheme:dark){body{background:#10243a;color:#ffe9a8}}</style>
<h1>Modo propio sin color-scheme</h1><p>Fondo azul noche y texto crema si usa el suyo.</p>"##;

type Hecho = Box<dyn FnOnce(String)>;

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn servir() -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", PORT))?;
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let texto = String::from_utf8_lossy(&buf).into_owned();
                let pagina = match texto.split(' ').nth(1).unwrap_or("/") {
                    "/marco" => MARCO,
                    "/propia" => PROPIA,
                    "/media" => MEDIA,
                    "/anidado" => ANIDADO,
                    "/hoja" => HOJA,
                    "/sinfondo" => SINFONDO,
                    _ => CLARA,
                };
                let respuesta = format!(
                    "HTTP/1.1 200 OK
Content-Type: text/html; charset=utf-8
Content-Length: {}
                 Cache-Control: no-store
Connection: close

{pagina}",
                    pagina.len()
                );
                let _ = stream.write_all(respuesta.as_bytes());
            });
        }
    });
    Ok(())
}

fn valor(json: &str, clave: &str) -> Option<String> {
    let marca = format!("\"{clave}\":");
    let resto = json[json.find(&marca)? + marca.len()..].trim_start();
    if let Some(texto) = resto.strip_prefix('"') {
        let mut salida = String::new();
        let mut chars = texto.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(salida),
                '\\' => salida.push(chars.next()?),
                otro => salida.push(otro),
            }
        }
        None
    } else {
        let fin = resto.find([',', '}']).unwrap_or(resto.len());
        Some(resto[..fin].to_owned())
    }
}

fn cdp(metodo: &'static str, params: &str, hecho: impl FnOnce(String) + 'static) {
    let hecho: Hecho = Box::new(hecho);
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            let _ = view.call_devtools_method(metodo, params, move |r| {
                hecho(match r {
                    Ok(texto) => texto,
                    Err(err) => format!("FALLO {metodo}: {err}"),
                });
            });
        }
    });
}

fn foto(nombre: &'static str) {
    cdp("Page.captureScreenshot", "{\"format\":\"png\"}", move |r| {
        let datos = valor(&r, "data").unwrap_or_default();
        let _ = std::fs::write(format!("{DATA_DIR}/{nombre}.b64"), datos);
        println!("foto {nombre}");
    });
}

fn ir(ruta: &str) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            let _ = view.navigate(ruta);
        }
    });
}

fn noche(on: bool) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            println!("noche {on}: {:?}", view.set_night(on).is_ok());
        }
    });
}

fn fondo(rgb: u32) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            let _ = view.set_background(rgb);
        }
    });
}

/// Un paso cada segundo.
fn paso(n: u32) {
    match n {
        1 => {
            foto("0-noche-de-nacimiento");
            noche(false);
            VIEW.with(|v| {
                if let Some(view) = v.borrow().as_ref() {
                    let _ = view.set_color_scheme(false);
                }
            });
            ir("http://localhost:18482/sinfondo");
        }
        3 => foto("1-sinfondo-dia"),
        4 => noche(true),
        5 => foto("2-sinfondo-noche"),
        6 => fondo(0x12_12_12),
        7 => foto("3-sinfondo-fondo-oscuro"),
        8 => ir("http://localhost:18482/"),
        10 => foto("4-clara-otro-marco"),
        11 => ir("http://127.0.0.1:18482/media"),
        13 => foto("5-media-tema-claro"),
        14 => ir("http://localhost:18482/sinfondo"),
        16 => {
            foto("6-vuelve");
        }
        17 => {
            noche(false);
            fondo(0xFF_FF_FF);
        }
        18 => foto("7-quitado"),
        19 => noche(true),
        20 => noche(false),
        21 => noche(true),
        22 => foto("8-puesto-otra-vez"),
        // Una sesion ajena que se suelta (F12, video flotante): sin volver a poner nada.
        23 => cdp("Target.getTargetInfo", "{}", |r| {
            let id = valor(&r, "targetId").unwrap_or_default();
            cdp(
                "Target.attachToTarget",
                &format!("{{\"targetId\":\"{id}\",\"flatten\":true}}"),
                |r| {
                    let s = valor(&r, "sessionId").unwrap_or_default();
                    println!("sesion ajena {}", s.len());
                    cdp(
                        "Target.detachFromTarget",
                        &format!("{{\"sessionId\":\"{s}\"}}"),
                        |r| println!("suelta: {r}"),
                    );
                },
            );
        }),
        25 => foto("9-sesion-ajena-suelta"),
        26 | 30 | 34 => ir("http://localhost:18482/"),
        28 => foto("10-clara"),
        32 => foto("11-clara"),
        36 => foto("12-clara"),
        29 | 33 => ir("http://localhost:18482/sinfondo"),
        // Suspender con el modo puesto, quitarlo dormida y volver.
        37 => VIEW.with(|v| {
            if let Some(view) = v.borrow().as_ref() {
                let _ = view.set_visible(false);
            }
        }),
        38 => VIEW.with(|v| {
            if let Some(view) = v.borrow().as_ref() {
                let _ = view.try_suspend(|r| println!("suspendida: {:?}", r.ok()));
            }
        }),
        40 => VIEW.with(|v| {
            if let Some(view) = v.borrow().as_ref() {
                println!("sigue suspendida: {:?}", view.is_suspended().ok());
                println!("quitar dormida: {:?}", view.set_night(false).is_ok());
                println!("despues: {:?}", view.is_suspended().ok());
            }
        }),
        42 => VIEW.with(|v| {
            if let Some(view) = v.borrow().as_ref() {
                println!("al final: {:?}", view.is_suspended().ok());
                let _ = view.resume();
                let _ = view.set_visible(true);
            }
        }),
        43 => foto("13-vuelve-sin-noche"),
        45 => salir(),
        _ => {}
    }
}

fn salir() {
    println!("fin");
    // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
    unsafe { PostQuitMessage(0) };
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let n = TICKS.with(|t| {
                t.set(t.get() + 1);
                t.get()
            });
            if n >= 12 && n.is_multiple_of(4) {
                paso((n - 8) / 4);
            }
            if n > 1200 {
                println!("!!! tiempo agotado");
                salir();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            salir();
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos tal cual de la cola de mensajes.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    tn_webview::init_com()?;
    servir()?;
    // SAFETY: sin precondiciones; devuelve el módulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnWebviewG16"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estáticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase de ventana".into());
    }
    // SAFETY: la clase quedó registrada; ventana de herramientas sin activación, fuera de la
    // pantalla.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("TnWebviewG16"),
            w!("tn-webview g16"),
            WS_OVERLAPPEDWINDOW,
            -32_000,
            100,
            900,
            600,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: `hwnd` es la ventana recién creada en este hilo; no activa.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 250, None);
    }
    std::fs::create_dir_all(DATA_DIR)?;
    let environment = Environment::create(Path::new(DATA_DIR))?;
    println!(
        "runtime de WebView2: {}",
        environment.browser_version().unwrap_or_default()
    );
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        view.set_event_handler(|event| {
            if matches!(event, WebViewEvent::DomReady) {
                println!("página lista");
            }
        });
        // Antes de la primera navegación, como lo hace la aplicación.
        println!("noche antes de navegar: {:?}", view.set_night(true).ok());
        let _ = view.navigate(&format!("http://localhost:{PORT}/"));
        let _ = view.set_visible(true);
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
    })?;
    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estándar en el hilo que creó la ventana.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` fue llenado por `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    VIEW.with(|slot| slot.borrow_mut().take());
    Ok(())
}

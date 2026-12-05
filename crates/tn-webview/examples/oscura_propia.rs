//! Prueba (no es parte del producto): una página que ya es oscura por su cuenta y no lo declara
//! (como WhatsApp con su tema oscuro) no se debe oscurecer otra vez: ni sus tonos ni sus fotos
//! claras cambian con el modo nocturno. Una página clara se sigue oscureciendo.
//!
//! Compara capturas del motor con el modo puesto y sin él: en la oscura deben ser idénticas y en
//! la clara distintas. Deja los PNG en base64 en `D:\TECNONAV-BUILD\datos-prueba\oscura-propia`.
//!
//! Ventana fuera de la pantalla y sin activar.
//! Uso: `cargo run -p tn-webview --example oscura_propia`.

use std::{
    cell::RefCell,
    error::Error,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    rc::Rc,
    thread,
};

use tn_webview::{Environment, WebView};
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

const PORT: u16 = 18_493;
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\oscura-propia";

/// Imágenes PNG que el motor clasifica: una captura clara (hoja blanca con renglones) y un ícono
/// negro sobre blanco. Se leen de `DATA_DIR` (`foto.png` e `icono.png`).
const FOTOS_PNG: [&str; 2] = ["foto.png", "icono.png"];
const IMAGENES: &str = r#"<img width="240" height="150" src="/foto.png"> <img width="48" height="48" src="/icono.png">"#;

fn oscura() -> String {
    format!(
        r##"<!doctype html><title>oscura</title><style>
body{{margin:0;background:#111b21;color:#e9edef;font:15px sans-serif}}
header{{background:#202c33;padding:14px}}main{{padding:16px}}
.burbuja{{background:#005c4b;border-radius:8px;padding:8px 10px;display:inline-block;margin:6px 0}}
</style><header>Chats</header><main><div class="burbuja">Mensaje propio en verde</div><br>
{IMAGENES}<p>Texto claro sobre fondo oscuro.</p></main>"##
    )
}

fn clara() -> String {
    format!(
        r##"<!doctype html><title>clara</title><style>
body{{margin:0;background:#fff;color:#222;font:15px sans-serif}}main{{padding:16px}}
</style><main><h1>Pagina clara</h1><p>Texto oscuro sobre blanco.</p>{IMAGENES}</main>"##
    )
}

fn servir() -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", PORT))?;
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let pedido = String::from_utf8_lossy(&buf).into_owned();
                let ruta = pedido.split(' ').nth(1).unwrap_or("/");
                let (tipo, cuerpo) = match ruta.trim_start_matches('/') {
                    "clara" => ("text/html; charset=utf-8", clara().into_bytes()),
                    nombre if FOTOS_PNG.contains(&nombre) => (
                        "image/png",
                        std::fs::read(format!("{DATA_DIR}/{nombre}")).unwrap_or_default(),
                    ),
                    _ => ("text/html; charset=utf-8", oscura().into_bytes()),
                };
                let cabecera = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    cuerpo.len()
                );
                let _ = stream.write_all(cabecera.as_bytes());
                let _ = stream.write_all(&cuerpo);
            });
        }
    });
    Ok(())
}

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static FOTOS: RefCell<Vec<(&'static str, Rc<str>)>> = const { RefCell::new(Vec::new()) };
}

fn with_view(f: impl FnOnce(&WebView)) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            f(view);
        }
    });
}

/// Saca el valor de texto `"data":"…"` de la respuesta del motor.
fn datos(json: &str) -> String {
    json.split("\"data\":\"")
        .nth(1)
        .and_then(|resto| resto.split('"').next())
        .unwrap_or_default()
        .to_owned()
}

fn foto(nombre: &'static str) {
    with_view(|view| {
        let _ =
            view.call_devtools_method("Page.captureScreenshot", "{\"format\":\"png\"}", move |r| {
                let png = r.map(|texto| datos(&texto)).unwrap_or_default();
                let _ = std::fs::write(format!("{DATA_DIR}/{nombre}.b64"), &png);
                FOTOS.with(|f| f.borrow_mut().push((nombre, Rc::from(png.as_str()))));
            });
    });
}

fn igual(a: &str, b: &str) -> Option<bool> {
    FOTOS.with(|f| {
        let f = f.borrow();
        let x = f.iter().find(|(n, _)| *n == a)?;
        let y = f.iter().find(|(n, _)| *n == b)?;
        Some(!x.1.is_empty() && x.1 == y.1)
    })
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let t = TICKS.with(|c| {
                c.set(c.get() + 1);
                c.get()
            });
            // Un tic cada 250 ms. La página oscura carga con el modo puesto; `night.js` pasa al
            // cargar y otra vez a los 1,5 s.
            match t {
                20 => foto("oscura-noche"),
                22 => with_view(|v| {
                    let _ = v.set_night(false);
                }),
                28 => foto("oscura-sin"),
                30 => with_view(|v| {
                    let _ = v.navigate(&format!("http://127.0.0.1:{PORT}/clara"));
                }),
                40 => foto("clara-sin"),
                42 => with_view(|v| {
                    let _ = v.set_night(true);
                }),
                52 => foto("clara-noche"),
                56 => {
                    let oscura = igual("oscura-noche", "oscura-sin");
                    let clara = igual("clara-noche", "clara-sin");
                    println!("oscura sin cambios con el modo: {oscura:?} (se espera Some(true))");
                    println!(
                        "clara oscurecida con el modo: {:?} (se espera Some(true))",
                        clara.map(|c| !c)
                    );
                    let bien = oscura == Some(true) && clara == Some(false);
                    println!(
                        "{}",
                        if bien {
                            "RESULTADO: bien"
                        } else {
                            "RESULTADO: FALLA"
                        }
                    );
                    // SAFETY: sin precondiciones.
                    unsafe { PostQuitMessage(i32::from(!bien)) };
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: sin precondiciones.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: reenvío estándar al procedimiento por omisión.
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
        lpszClassName: w!("TnOscuraPropia"),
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
            w!("TnOscuraPropia"),
            w!("tn-webview oscura propia"),
            WS_OVERLAPPEDWINDOW,
            -32_000,
            100,
            700,
            500,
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
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        // Antes de la primera navegación, como lo hace la aplicación.
        let _ = view.set_night(true);
        let _ = view.navigate(&format!("http://127.0.0.1:{PORT}/"));
        let _ = view.set_visible(true);
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
    })?;
    let mut msg = MSG::default();
    let mut code = 0;
    // SAFETY: bucle de mensajes estándar en el hilo que creó la ventana.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` fue llenado por `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if msg.wParam.0 != 0 {
        code = 1;
    }
    VIEW.with(|slot| slot.borrow_mut().take());
    std::process::exit(code);
}

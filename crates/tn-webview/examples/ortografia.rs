//! LABORATORIO (prueba, no es parte del producto): qué entrega el motor en el menú de clic derecho
//! sobre una palabra mal escrita y si el comando de una sugerencia la corrige.
//!
//! Página local en 127.0.0.1 con un `textarea` en español; el texto se escribe con
//! `Input.insertText` y el clic derecho con `Input.dispatchMouseEvent` (no mueven el ratón ni tocan
//! el foco de la persona). Ventana FUERA de la pantalla, sin activar. Datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\ortografia`. Termina sola (unos 35 s).
//!
//! Uso: `cargo run -p tn-webview --example ortografia`.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
};

use tn_webview::{
    ContextMenuRequest, Environment, MenuItem, UiEvent, UiOptions, WebView, WebViewEvent,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, MSG,
            PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow,
            TranslateMessage, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};

const PORT: u16 = 18463;
const DATA: &str = r"D:\TECNONAV-BUILD\datos-prueba\ortografia";
const PAGE: &str = "<!doctype html><html lang=es><meta charset=utf-8><title>lab</title>\
<style>body{margin:0;font:20px monospace}</style>\
<textarea id=t spellcheck=true lang=es style='position:absolute;left:10px;top:10px;width:700px;\
height:200px;font:20px monospace'></textarea>";

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static BEST: RefCell<String> = const { RefCell::new(String::new()) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static CHOSEN: Cell<bool> = const { Cell::new(false) };
    static FAILED: Cell<bool> = const { Cell::new(false) };
}

fn say(text: &str) {
    println!("{text}");
    let _ = std::io::stdout().flush();
}

/// Página con el campo dentro de un marco de otro origen (`localhost` contra `127.0.0.1`).
const FRAMED: &str = "<!doctype html><meta charset=utf-8><title>lab</title>\
<style>body{margin:0}</style><iframe src='http://localhost:18463/campo' \
style='position:absolute;left:0;top:0;width:800px;height:300px;border:0'></iframe>\
<script>onmessage=function(e){window.ultimo=e.data}</script>";

fn serve(mut stream: TcpStream) {
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).unwrap_or(0);
    let request = String::from_utf8_lossy(&buf[..n]);
    let body = if request.starts_with("GET /marco") {
        FRAMED.to_owned()
    } else {
        format!(
            "{PAGE}<script>t.oninput=function(){{if(parent!==self)parent.postMessage(t.value,'*')}}</script>"
        )
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn with_view(f: impl FnOnce(&WebView)) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            f(view);
        }
    });
}

fn cdp(method: &str, params: &str) {
    with_view(|view| {
        if view.call_devtools_method(method, params, |_| {}).is_err() {
            say("  fallo una llamada del protocolo");
        }
    });
}

fn click(button: &str, x: i32, y: i32) {
    for kind in ["mousePressed", "mouseReleased"] {
        cdp(
            "Input.dispatchMouseEvent",
            &format!(r#"{{"type":"{kind}","x":{x},"y":{y},"button":"{button}","clickCount":1}}"#),
        );
    }
}

fn print_items(items: &[MenuItem], indent: usize) {
    for item in items {
        say(&format!(
            "{:indent$}id {:>6} | {:<26} | {:?} | {:?} | {:?}{}",
            "",
            item.id,
            item.name,
            item.key,
            item.label,
            item.kind,
            if item.enabled { "" } else { " (apagado)" },
        ));
        print_items(&item.children, indent + 4);
    }
}

fn on_menu(request: ContextMenuRequest) {
    say(&format!(
        "menu: editable={} seleccion={:?} mal escrita={:?}",
        request.editable,
        request.selection,
        request.misspelled()
    ));
    print_items(&request.items, 2);
    let Some(word) = request.misspelled().map(str::to_owned) else {
        say("sin palabra marcada");
        request.dismiss();
        return;
    };
    let start = std::time::Instant::now();
    let found = thread::spawn(move || tn_webview::spelling_suggestions(&word))
        .join()
        .unwrap_or_default();
    say(&format!(
        "  sugerencias en {} ms: {found:?}",
        start.elapsed().as_millis()
    ));
    request.dismiss();
    if let Some(best) = found.first() {
        CHOSEN.with(|c| c.set(true));
        BEST.with(|b| *b.borrow_mut() = best.clone());
    }
}

fn on_tick() {
    let tick = TICK.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    match tick {
        // Tras cargar: foco emulado, clic en el campo y texto.
        4 => {
            cdp("Emulation.setFocusEmulationEnabled", r#"{"enabled":true}"#);
            click("left", 200, 100);
        }
        6 => cdp(
            "Input.insertText",
            r#"{"text":"la fecha de naciemiento es hoy "}"#,
        ),
        // «naciemiento» va de la columna 12 a la 22: 12 px por letra a 20 px monoespaciada. El
        // motor revisa en sus ratos libres: se intenta varias veces.
        20 | 30 | 40 | 50 if !CHOSEN.with(Cell::get) => {
            // Si el corrector no estaba listo con el primer texto, escribir más lo hace revisar.
            click("left", 600, 24);
            cdp("Input.insertText", r#"{"text":"y ya "}"#);
        }
        14 | 24 | 34 | 44 | 54 if !CHOSEN.with(Cell::get) => {
            click("right", 10 + 3 + 17 * 11, 24);
        }
        // La corrección se escribe sin el foco emulado: peor caso, la ventana no está activa.
        57 => cdp("Emulation.setFocusEmulationEnabled", r#"{"enabled":false}"#),
        58 => {
            let best = BEST.with(|b| b.borrow().clone());
            with_view(|view| {
                let _ = view.insert_text(&best);
            });
        }
        62 => with_view(|view| {
            let _ = view.execute_script(
                "document.title='v:'+(window.ultimo||document.getElementById('t').value)",
            );
        }),
        66 => {
            FAILED.with(|f| f.set(f.get() || !CHOSEN.with(Cell::get)));
            // SAFETY: sin precondiciones.
            unsafe { PostQuitMessage(0) };
        }
        _ => {}
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            on_tick();
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: sin precondiciones.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos tal cual de la cola de mensajes.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    // Un perfil distinto por corrida si se da un nombre.
    let data = Path::new(DATA).join(std::env::args().nth(1).unwrap_or_else(|| "base".into()));
    std::fs::create_dir_all(&data)?;
    let listener = TcpListener::bind(("127.0.0.1", PORT))?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || serve(stream));
        }
    });
    tn_webview::init_com()?;
    // SAFETY: sin precondiciones.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnOrtografia"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase".into());
    }
    // SAFETY: clase registrada; argumentos válidos. Fuera de la pantalla y sin activarse.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("TnOrtografia"),
            w!("ortografia"),
            WS_OVERLAPPEDWINDOW,
            -32000,
            100,
            1000,
            700,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: ventana recién creada en este hilo; no se activa.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    let environment = Environment::create(&data)?;
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                say(&format!("error al crear la vista: {err}"));
                return;
            }
        };
        view.set_event_handler(|event| {
            if let WebViewEvent::TitleChanged(title) = event
                && let Some(value) = title.strip_prefix("v:")
            {
                let fixed = value.contains("nacimiento") && !value.contains("naciemiento");
                say(&format!(
                    "valor final: {value:?} -> {}",
                    if fixed { "CORREGIDO" } else { "SIN CORREGIR" }
                ));
                FAILED.with(|f| f.set(f.get() || !fixed));
            }
        });
        view.set_ui_handler(|event| {
            if let UiEvent::ContextMenu(request) = event {
                on_menu(request);
            }
        });
        let _ = view.set_ui_options(UiOptions::all());
        let mut rect = RECT::default();
        // SAFETY: ventana de este hilo; local vivo.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let _ = view.set_bounds(0, 0, rect.right, rect.bottom);
        let _ = view.set_visible(true);
        let path = std::env::args().nth(2).unwrap_or_default();
        let _ = view.navigate(&format!("http://127.0.0.1:{PORT}/{path}"));
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
        // SAFETY: ventana de este hilo.
        unsafe { SetTimer(Some(hwnd), 1, 500, None) };
    })?;
    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estándar.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` lo llenó `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    VIEW.with(|slot| slot.borrow_mut().take());
    let failed = FAILED.with(Cell::get);
    say(if failed {
        "RESULTADO: FALLA"
    } else {
        "RESULTADO: OK"
    });
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

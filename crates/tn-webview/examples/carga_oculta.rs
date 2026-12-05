//! Prueba de laboratorio (6.2, carga eterna en Gmail): ¿llega el fin de carga a una vista que
//! carga oculta o con el uso de memoria en LOW? Ventana FUERA de la pantalla y sin quitar el
//! foco; página local con 40 imágenes sin `loading=lazy`. Imprime los avisos de carga y los
//! mensajes de intervención de la consola, «activa» la vista a los 8 s y sale sola a los 16 s.
//!
//! Uso: `carga_oculta normal | oculta | baja` (baja = oculta y memoria LOW, como una pestaña de
//! fondo de TECNO NAV).

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
    time::Instant,
};

use tn_webview::{DevToolsSubscription, Environment, WebView, WebViewEvent};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
            GetSystemMetrics, MSG, PostQuitMessage, RegisterClassW, SM_CXVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage,
            WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};

const PORT: u16 = 18461;

/// PNG de 1x1 píxel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static SUBS: RefCell<Vec<DevToolsSubscription>> = const { RefCell::new(Vec::new()) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static START: Cell<Option<Instant>> = const { Cell::new(None) };
    static MODE: RefCell<String> = const { RefCell::new(String::new()) };
}

fn t() -> String {
    let ms = START.with(|s| s.get().map_or(0, |s| s.elapsed().as_millis()));
    format!("[{:>5} ms]", ms)
}

fn page() -> String {
    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><title>imagenes</title><body style=margin:0>\
         <script>addEventListener('load',()=>{document.title='load '+performance.now().toFixed(0)})</script>",
    );
    for i in 0..40 {
        html.push_str(&format!(
            "<div style=height:400px><img src=/img{i}.png width=300 height=300></div>"
        ));
    }
    html
}

fn serve(mut stream: TcpStream) {
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]);
    let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
    if path.ends_with(".png") {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            PNG.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(PNG);
    } else {
        let body = page();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body.as_bytes());
    }
}

fn on_tick(second: u32) {
    VIEW.with(|slot| {
        let slot = slot.borrow();
        let Some(view) = slot.as_ref() else {
            return;
        };
        if second == 8 {
            println!("{} --- se activa la vista: visible y memoria normal", t());
            let _ = view.set_visible(true);
            let _ = view.set_low_memory(false);
            view.check_loading();
        }
        if second == 12 {
            view.check_loading();
        }
    });
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let second = TICK.with(|tick| {
                tick.set(tick.get() + 1);
                tick.get()
            });
            if second >= 16 {
                println!("{} --- fin", t());
                // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
                unsafe { PostQuitMessage(0) };
            } else {
                on_tick(second);
            }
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
    let mode = std::env::args().nth(1).unwrap_or_else(|| "baja".into());
    println!("modo: {mode}");
    MODE.with(|m| *m.borrow_mut() = mode.clone());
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
        lpszClassName: w!("TnCargaOculta"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase".into());
    }
    // SAFETY: sin precondiciones.
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) }
        .saturating_add(200);
    // SAFETY: clase registrada; argumentos válidos.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("TnCargaOculta"),
            w!("carga oculta"),
            WS_OVERLAPPEDWINDOW,
            x,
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
        SetTimer(Some(hwnd), 1, 1000, None);
    }

    let environment =
        Environment::create(Path::new(r"D:\TECNONAV-BUILD\datos-prueba\carga-oculta"))?;
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        view.set_event_handler(|event| match event {
            WebViewEvent::LoadingChanged(l) => println!("{} LoadingChanged({l})", t()),
            WebViewEvent::TitleChanged(title) => println!("{} TitleChanged({title})", t()),
            _ => {}
        });
        let mut rect = RECT::default();
        // SAFETY: ventana de este hilo; local vivo.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let _ = view.set_bounds(0, 0, rect.right, rect.bottom);
        if let Ok(sub) = view.subscribe_devtools_event("Log.entryAdded", |json| {
            if json.contains("ntervention") || json.contains("lazily") {
                let text: String = json.chars().take(220).collect();
                println!("{} consola: {text}", t());
            }
        }) {
            SUBS.with(|s| s.borrow_mut().push(sub));
        }
        let _ = view.call_devtools_method("Log.enable", "{}", |_| {});
        let mode = MODE.with(|m| m.borrow().clone());
        match mode.as_str() {
            "normal" => {
                let _ = view.set_visible(true);
            }
            "oculta" => {
                let _ = view.set_visible(false);
            }
            _ => {
                let _ = view.set_visible(false);
                let _ = view.set_low_memory(true);
            }
        }
        START.with(|s| s.set(Some(Instant::now())));
        if let Err(err) = view.navigate(&format!("http://127.0.0.1:{PORT}/")) {
            println!("error al navegar: {err}");
        }
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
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
    SUBS.with(|s| s.borrow_mut().clear());
    VIEW.with(|slot| slot.borrow_mut().take());
    Ok(())
}

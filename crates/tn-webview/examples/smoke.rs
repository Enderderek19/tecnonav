//! Ejemplo de humo: ventana Win32 mínima, FUERA de la pantalla y sin quitar el foco, con una
//! vista asíncrona. Navega a `https://example.com`, bloquea peticiones a `/blocked-by-test`,
//! cancela la navegación a `https://example.org/`, suspende y reanuda la vista, prueba el
//! puente interno (página servida desde un host interno que envía un mensaje, página `data:`
//! cuyo mensaje debe descartarse y `execute_script` que cambia el título), imprime cada
//! evento y termina sola a los 12 segundos.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    path::Path,
};

use tn_webview::{Environment, RequestDecision, WebView, WebViewEvent};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
            GetSystemMetrics, MSG, PostQuitMessage, RegisterClassW, SM_CXVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage,
            WM_DESTROY, WM_MOVE, WM_SIZE, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};

/// Página que, al cargar, pide un recurso bloqueado y navega a la dirección vetada.
const TRIGGER_PAGE: &str = "data:text/html,<script>\
fetch('https://example.com/blocked-by-test').catch(e=>0);\
setTimeout(()=>{location.href='https://example.org/'},300);\
</script>";

/// Origen de las páginas internas de la prueba.
const INTERNAL_HOST: &str = "interno.tecnonav.example";
const INTERNAL_ORIGIN: &str = "https://interno.tecnonav.example";
const INTERNAL_DIR: &str = r"D:\TECNONAV-BUILD\smoke-interno";

/// Página interna: al cargar envía un mensaje por el puente.
const INTERNAL_HTML: &str = "<!doctype html><title>interno</title>\
<script>window.chrome.webview.postMessage({tipo: \"hola\", n: 1});</script>";

/// Página `data:` que intenta usar el puente: su mensaje no debe llegar como `InternalMessage`.
const DATA_PAGE: &str = "data:text/html,<title>externo</title>\
<script>window.chrome.webview.postMessage({tipo:'intruso',n:2});</script>";

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICK: Cell<u32> = const { Cell::new(0) };
}

/// Ajusta la vista al área cliente de la ventana.
fn fit(hwnd: HWND) {
    let mut rect = RECT::default();
    // SAFETY: `hwnd` es la ventana de este hilo y `rect` es un local vivo.
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    VIEW.with(|view| {
        if let Some(view) = view.borrow().as_ref() {
            let _ = view.set_bounds(0, 0, rect.right - rect.left, rect.bottom - rect.top);
        }
    });
}

/// Acciones de la línea de tiempo, una por segundo.
fn on_tick(second: u32) {
    VIEW.with(|slot| {
        let slot = slot.borrow();
        let Some(view) = slot.as_ref() else {
            return;
        };
        match second {
            2 => {
                println!("--- 2 s: página con fetch bloqueado y navegación vetada");
                if let Err(err) = view.navigate(TRIGGER_PAGE) {
                    println!("error al navegar a la página de prueba: {err}");
                }
            }
            4 => {
                println!("--- 4 s: ocultar y suspender");
                let _ = view.set_visible(false);
                let result = view.try_suspend(|result| println!("try_suspend -> {result:?}"));
                if let Err(err) = result {
                    println!("error en try_suspend: {err}");
                }
            }
            6 => {
                println!("is_suspended = {:?}", view.is_suspended());
                println!("--- 6 s: reanudar");
                println!("resume -> {:?}", view.resume());
                println!("is_suspended = {:?}", view.is_suspended());
                println!("set_low_memory(true) -> {:?}", view.set_low_memory(true));
                println!("is_playing_audio = {:?}", view.is_playing_audio());
                let _ = view.set_visible(true);
            }
            7 => {
                println!("--- 7 s: página interna (esperado: DomReady e InternalMessage)");
                if let Err(err) = view.navigate("https://interno.tecnonav.example/prueba.html") {
                    println!("error al navegar a la página interna: {err}");
                }
            }
            8 => {
                println!("--- 8 s: execute_script (esperado: TitleChanged(\"cambiado\"))");
                println!(
                    "execute_script -> {:?}",
                    view.execute_script("document.title = 'cambiado'")
                );
            }
            9 => {
                println!("--- 9 s: página data: (esperado: ningún InternalMessage)");
                if let Err(err) = view.navigate(DATA_PAGE) {
                    println!("error al navegar a la página data: {err}");
                }
            }
            _ => {}
        }
    });
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            fit(hwnd);
            LRESULT(0)
        }
        WM_MOVE => {
            VIEW.with(|view| {
                if let Some(view) = view.borrow().as_ref() {
                    let _ = view.notify_parent_moved();
                }
            });
            LRESULT(0)
        }
        WM_TIMER => {
            let second = TICK.with(|tick| {
                tick.set(tick.get() + 1);
                tick.get()
            });
            if second >= 12 {
                println!("--- 12 segundos: fin");
                // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
                unsafe { PostQuitMessage(0) };
            } else {
                on_tick(second);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos tal cual de la cola de mensajes.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    tn_webview::init_com()?;

    // SAFETY: sin precondiciones; devuelve el módulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnWebviewSmoke"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estáticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase de ventana".into());
    }
    // Fuera de la pantalla: a la derecha del escritorio virtual, para no molestar a nadie.
    // SAFETY: `GetSystemMetrics` no tiene precondiciones.
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) }
        .saturating_add(200);
    // SAFETY: la clase quedó registrada; los demás argumentos son valores válidos.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("TnWebviewSmoke"),
            w!("tn-webview smoke"),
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
    // SAFETY: `hwnd` es la ventana recién creada en este hilo. `SW_SHOWNOACTIVATE` no
    // le quita el foco a nadie.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 1000, None);
    }

    // Carpeta de la página interna (se crea si falta; no se borra nada).
    std::fs::create_dir_all(INTERNAL_DIR)?;
    std::fs::write(Path::new(INTERNAL_DIR).join("prueba.html"), INTERNAL_HTML)?;

    let environment = Environment::create(Path::new(r"D:\TECNONAV-BUILD\smoke-webview-data"))?;
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        view.set_event_handler(|event| match event {
            WebViewEvent::FaviconChanged(bytes) => {
                println!("evento: FaviconChanged({} bytes)", bytes.len());
            }
            other => println!("evento: {other:?}"),
        });
        view.set_key_handler(|key| {
            println!("tecla: {key:?}");
            false
        });
        view.set_request_filter(|request| {
            if request.url.contains("/blocked-by-test") {
                println!(
                    "bloqueo: {} ({:?}) desde {}",
                    request.url, request.kind, request.document_url
                );
                RequestDecision::Block
            } else {
                RequestDecision::Allow
            }
        });
        println!(
            "map_internal_host -> {:?}",
            view.map_internal_host(INTERNAL_HOST, Path::new(INTERNAL_DIR))
        );
        view.set_internal_origin(INTERNAL_ORIGIN);
        view.set_navigation_guard(|url| url != "https://example.org/");
        if let Err(err) = view.navigate("https://example.com") {
            println!("error al navegar: {err}");
        }
        let _ = view.set_visible(true);
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
        fit(hwnd);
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
    // La vista se suelta antes que el entorno.
    VIEW.with(|slot| slot.borrow_mut().take());
    Ok(())
}

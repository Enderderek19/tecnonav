//! Laboratorio de la página de error de red propia (Etapa 10): con la página de error del motor
//! apagada, una dirección que no carga debe llegar a la aplicación como
//! `WebViewEvent::NavigationFailed` con el tipo correcto y el motor no debe mostrar la suya.
//!
//! Casos: `127.0.0.1` en un puerto cerrado (esperado: rechazada), `algo.invalid` (esperado:
//! nombre no resuelto) y, de contraste, el mismo puerto cerrado con la página del motor
//! encendida (el motor sí pone su título y su texto).
//!
//! Ventana FUERA de la pantalla (x = -32000), sin activar ni tomar el foco; datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\pagina-error`. Sin servidor ni hilos: el puerto está cerrado
//! a propósito. Un reloj de 1 s hace de guion de prueba y sale solo al terminar (o a los 45 s).
//!
//! Uso: `pagina_error`

use std::{cell::RefCell, error::Error, path::Path, time::Instant};

use tn_webview::{Environment, NavFailureKind, WebView, WebViewEvent};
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

/// Puerto en el que no escucha nadie.
const CLOSED: &str = "http://127.0.0.1:59999/ruta-privada?q=secreto";
const INVALID: &str = "http://algo.invalid/";

#[derive(Default)]
struct Lab {
    tick: u32,
    start: Option<Instant>,
    /// Fallos recibidos: (caso, tipo, dirección).
    failures: Vec<(u32, NavFailureKind, String)>,
    /// Caso en curso (1, 2 o 3).
    case: u32,
    /// Documento leído al final de cada caso: (caso, dirección, título, texto).
    probes: Vec<(u32, String, String, String)>,
}

thread_local! {
    static LAB: RefCell<Lab> = RefCell::new(Lab::default());
    /// Aparte de `LAB`: los eventos que llegan durante una llamada a la vista anotan en `LAB`.
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

fn t() -> String {
    let ms = LAB.with(|l| l.borrow().start.map_or(0, |s| s.elapsed().as_millis()));
    format!("[{ms:>5} ms]")
}

/// Pide al documento actual su título y su texto (protocolo de depuración) y lo anota.
fn probe(case: u32) {
    VIEW.with(|view| {
        let view = view.borrow();
        let Some(view) = view.as_ref() else {
            return;
        };
        let url = view.url().unwrap_or_default();
        let params = r#"{"expression":"JSON.stringify([document.title, document.body ? document.body.innerText.slice(0,70) : ''])","returnByValue":true}"#;
        let _ = view.call_devtools_method("Runtime.evaluate", params, move |json| {
            let (title, text) = parse_probe(&json.unwrap_or_else(|e| e));
            println!("{} documento caso {case}: url={url} título={title:?} texto={text:?}", t());
            LAB.with(|lab| lab.borrow_mut().probes.push((case, url.clone(), title, text)));
        });
    });
}

/// Saca título y texto de la respuesta de `Runtime.evaluate` sin una biblioteca de JSON.
fn parse_probe(json: &str) -> (String, String) {
    let value = json
        .split("\"value\":\"")
        .nth(1)
        .and_then(|rest| rest.rsplit_once("\"}"))
        .map_or("", |(v, _)| v)
        .replace("\\\\\"", "\"")
        .replace("\\\"", "\"");
    let inner = value.trim_start_matches('[').trim_end_matches(']');
    match inner.split_once("\",\"") {
        Some((title, text)) => (
            title.trim_start_matches('"').to_owned(),
            text.trim_end_matches('"').to_owned(),
        ),
        None => (inner.to_owned(), String::new()),
    }
}

fn on_event(event: WebViewEvent) {
    match event {
        WebViewEvent::NavigationFailed(f) => {
            println!(
                "{} NavigationFailed kind={:?} estado={} (caso {})",
                t(),
                f.kind,
                f.status,
                LAB.with(|l| l.borrow().case)
            );
            let case = LAB.with(|lab| lab.borrow().case);
            // Como la aplicación: en el caso 4 se pone la página propia en su lugar.
            if case == 4 {
                VIEW.with(|view| {
                    if let Ok(view) = view.try_borrow()
                        && let Some(view) = view.as_ref()
                    {
                        let _ = view.show_html(
                            "<!doctype html><title>pagina propia</title><p>pagina propia de error",
                        );
                    }
                });
            }
            LAB.with(|lab| lab.borrow_mut().failures.push((case, f.kind, f.url)));
        }
        WebViewEvent::LoadingChanged(l) => println!("{} LoadingChanged({l})", t()),
        WebViewEvent::UrlChanged(url) => println!("{} UrlChanged({url})", t()),
        WebViewEvent::TitleChanged(title) => println!("{} TitleChanged({title:?})", t()),
        _ => {}
    }
}

fn navigate(case: u32, url: &str) {
    LAB.with(|lab| lab.borrow_mut().case = case);
    VIEW.with(|view| {
        if let Some(view) = view.borrow().as_ref() {
            println!("{} --- caso {case}: navegar", t());
            if let Err(err) = view.navigate(url) {
                println!("error al navegar: {err}");
            }
        }
    });
}

fn finish() {
    let (failures, probes) = LAB.with(|lab| {
        let lab = lab.borrow();
        (lab.failures.clone(), lab.probes.clone())
    });
    let kind_of = |case| failures.iter().find(|f| f.0 == case).map(|f| f.1);
    let blank = |case| {
        probes
            .iter()
            .find(|p| p.0 == case)
            .is_some_and(|p| p.2.is_empty() && p.3.is_empty())
    };
    // Segunda lectura (`probe_after`): tras los reintentos del motor la página propia sigue.
    let own = |case: u32| {
        let reads: Vec<_> = probes.iter().filter(|p| p.0 == case + 10).collect();
        reads.len() >= 2 && reads.iter().all(|p| p.2 == "pagina propia")
    };
    let engine_page = probes
        .iter()
        .find(|p| p.0 == 3)
        .is_some_and(|p| !p.2.is_empty() || !p.3.is_empty());
    let checks = [
        (
            "caso 1 llega NavigationFailed (puerto cerrado: UNKNOWN del motor = Other, o Refused)",
            matches!(
                kind_of(1),
                Some(NavFailureKind::Refused | NavFailureKind::Other)
            ),
        ),
        (
            "caso 2 llega NavigationFailed NameNotResolved (o Offline sin red)",
            matches!(
                kind_of(2),
                Some(NavFailureKind::NameNotResolved | NavFailureKind::Offline)
            ),
        ),
        ("caso 1: el motor no muestra su página", blank(1)),
        ("caso 2: el motor no muestra su página", blank(2)),
        (
            "caso 4: la página propia reemplaza a la vacía y se queda pese a los reintentos del motor",
            own(4),
        ),
        (
            "caso 3 (control): con la página del motor encendida sí la muestra",
            engine_page,
        ),
        ("caso 3 también avisa el fallo", kind_of(3).is_some()),
    ];
    let mut all = true;
    for (name, ok) in checks {
        println!(
            "{} {}: {name}",
            if ok { "OK  " } else { "FALLA" },
            if ok { "" } else { "!!" }
        );
        all &= ok;
    }
    println!(
        "{}",
        if all {
            "RESULTADO: todo bien"
        } else {
            "RESULTADO: hay fallas"
        }
    );
    // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
    unsafe { PostQuitMessage(0) };
}

fn on_tick(second: u32) {
    match second {
        1 => navigate(1, CLOSED),
        6 => {
            probe(1);
            navigate(2, INVALID);
        }
        14 => {
            probe(2);
            VIEW.with(|view| {
                if let Some(view) = view.borrow().as_ref() {
                    println!(
                        "{} --- se enciende la página de error del motor (control)",
                        t()
                    );
                    let _ = view.set_builtin_error_page(true);
                }
            });
            navigate(3, CLOSED);
        }
        20 => probe(3),
        22 => {
            println!(
                "{} --- caso 4 (como la aplicación): página propia en su lugar",
                t()
            );
            VIEW.with(|view| {
                if let Some(view) = view.borrow().as_ref() {
                    let _ = view.set_builtin_error_page(false);
                }
            });
            navigate(4, CLOSED);
        }
        25 => probe(14),
        31 => probe(14),
        33 => finish(),
        s if s >= 45 => {
            println!("{} tiempo agotado", t());
            finish();
        }
        _ => {}
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let second = LAB.with(|lab| {
                let mut lab = lab.borrow_mut();
                lab.tick += 1;
                lab.tick
            });
            on_tick(second);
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
    tn_webview::init_com()?;
    // SAFETY: sin precondiciones.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnPaginaError"),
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
            w!("TnPaginaError"),
            w!("pagina de error"),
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
        SetTimer(Some(hwnd), 1, 1000, None);
    }

    let environment =
        Environment::create(Path::new(r"D:\TECNONAV-BUILD\datos-prueba\pagina-error"))?;
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        view.set_event_handler(on_event);
        let mut rect = RECT::default();
        // SAFETY: ventana de este hilo; local vivo.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let _ = view.set_bounds(0, 0, rect.right, rect.bottom);
        if let Err(err) = view.set_builtin_error_page(false) {
            println!("no se pudo apagar la página de error del motor: {err}");
        }
        LAB.with(|lab| lab.borrow_mut().start = Some(Instant::now()));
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
    VIEW.with(|slot| slot.borrow_mut().take());
    Ok(())
}

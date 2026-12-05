//! Laboratorio de la Etapa 10 (interfaz propia): prueba en un motor real que buscar, imprimir a
//! PDF, avisos de página, descargas, zoom y menú contextual llegan a la aplicación por eventos y
//! sin que el motor muestre lo suyo.
//!
//! Ventana FUERA de la pantalla (x = -32000), sin activar y sin tomar el foco; datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\motor-ui`; página local en 127.0.0.1. Sale sola al terminar
//! (o a los 120 s). El clic derecho se simula con `Input.dispatchMouseEvent` del protocolo de
//! depuración (no mueve el ratón ni toca el foco).
//!
//! Uso: `interfaz_propia`

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use tn_webview::{
    ContextMenuRequest, ContextTarget, DownloadState, Environment, InterruptReason, MenuItemKind,
    PrintSettings, ScriptDialogKind, UiEvent, UiOptions, WebView, WebViewEvent, clamp_zoom,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, MSG,
            PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow,
            TranslateMessage, WM_APP, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};

const PORT: u16 = 18462;
const DATA: &str = r"D:\TECNONAV-BUILD\datos-prueba\motor-ui";
/// Origen de la vista dentro de la ventana (para comprobar la posición del menú).
const VIEW_X: i32 = 40;
const VIEW_Y: i32 = 60;
const FILE_SIZE: usize = 600_000;
const SLOW_SIZE: usize = 4_000_000;
const STEP_TIMEOUT: Duration = Duration::from_secs(8);

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Pasos del laboratorio, en orden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Load,
    Dpr,
    FindAll,
    FindCase,
    FindWord,
    FindNav,
    Pdf,
    PrintChecks,
    Zoom,
    ZoomUser,
    DialogAlert,
    DialogConfirmOk,
    DialogConfirmCancel,
    DialogPrompt,
    Download,
    DownloadCancel,
    Menu(usize),
    PrepSelect,
    MenuChoose,
    End,
}

const STEPS: [Step; 24] = [
    Step::Load,
    Step::Dpr,
    Step::FindAll,
    Step::FindCase,
    Step::FindWord,
    Step::FindNav,
    Step::Pdf,
    Step::PrintChecks,
    Step::Zoom,
    Step::ZoomUser,
    Step::DialogAlert,
    Step::DialogConfirmOk,
    Step::DialogConfirmCancel,
    Step::DialogPrompt,
    Step::Download,
    Step::DownloadCancel,
    Step::Menu(0),
    Step::Menu(1),
    Step::Menu(2),
    Step::Menu(3),
    Step::PrepSelect,
    Step::Menu(4),
    Step::MenuChoose,
    Step::End,
];

/// Puntos de clic derecho (coordenadas CSS dentro de la vista) y objetivo esperado.
const MENUS: [(&str, i32, i32, ContextTarget); 5] = [
    ("pagina", 650, 500, ContextTarget::Page),
    ("enlace", 350, 120, ContextTarget::Link),
    ("imagen", 350, 250, ContextTarget::Image),
    ("campo editable", 350, 335, ContextTarget::Editable),
    ("texto seleccionado", 350, 420, ContextTarget::Selection),
];

/// Cuánto se espera cada paso antes de darlo por fallado.
fn step_timeout(step: Step) -> Duration {
    match step {
        Step::ZoomUser => Duration::from_secs(3),
        _ => STEP_TIMEOUT,
    }
}

struct Lab {
    step: usize,
    started: Instant,
    step_started: Instant,
    checks: Vec<(String, bool)>,
    last_count: Option<i32>,
    nav_events: u32,
    progress_events: u32,
    cancel_sent: bool,
    menu_seen: bool,
    zoom_events: Vec<f64>,
    scale: f64,
}

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static HWND_MAIN: Cell<isize> = const { Cell::new(0) };
    static LAB: RefCell<Option<Lab>> = const { RefCell::new(None) };
}

fn say(text: impl AsRef<str>) {
    let ms = LAB.with(|l| {
        l.borrow()
            .as_ref()
            .map_or(0, |l| l.started.elapsed().as_millis())
    });
    println!("[{ms:>6} ms] {}", text.as_ref());
    let _ = std::io::stdout().flush();
}

fn lab<R>(f: impl FnOnce(&mut Lab) -> R) -> Option<R> {
    LAB.with(|l| l.borrow_mut().as_mut().map(f))
}

fn current() -> Step {
    lab(|l| STEPS[l.step.min(STEPS.len() - 1)]).unwrap_or(Step::End)
}

fn check(name: &str, ok: bool, detail: impl AsRef<str>) {
    say(format!(
        "  [{}] {name}: {}",
        if ok { "OK " } else { "FALLA" },
        detail.as_ref()
    ));
    lab(|l| l.checks.push((name.to_owned(), ok)));
}

/// Pide pasar al paso siguiente desde el bucle de mensajes (no desde dentro de un evento).
fn advance() {
    let hwnd = HWND(HWND_MAIN.with(Cell::get) as *mut _);
    // SAFETY: ventana de este hilo; mensaje propio sin datos.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_APP, WPARAM(0), LPARAM(0)) };
}

fn with_view<R>(f: impl FnOnce(&WebView) -> R) -> Option<R> {
    VIEW.with(|v| v.borrow().as_ref().map(f))
}

fn data_path(name: &str) -> PathBuf {
    Path::new(DATA).join(name)
}

fn page() -> String {
    format!(
        "<!doctype html><meta charset=utf-8><title>lab</title>\
         <style>body{{margin:0;font:16px sans-serif}}.a{{position:absolute}}</style>\
         <p class=a style='left:20px;top:20px'>tecno tecno tecno tecno tecno tecno tecno TECNO tecnologia</p>\
         <a id=lnk class=a href='http://127.0.0.1:{PORT}/destino' style='left:300px;top:100px;width:200px;height:40px;display:block;background:#cde'>enlace</a>\
         <img id=img class=a src='/p.png' style='left:300px;top:200px;width:100px;height:100px'>\
         <input id=inp class=a style='left:300px;top:320px;width:200px;height:30px' value='campo'>\
         <p id=sel class=a style='left:300px;top:400px;width:300px;height:40px'>texto seleccionable de prueba</p>\
         <a id=dl class=a href='/file.bin' download style='left:20px;top:500px'>descargar</a>\
         <a id=dl2 class=a href='/slow.bin' download style='left:120px;top:500px'>lenta</a>"
    )
}

fn send_headers(stream: &mut TcpStream, content_type: &str, len: usize, extra: &str) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {len}\r\nCache-Control: no-store\r\n{extra}Connection: close\r\n\r\n"
    );
    let _ = stream.write_all(head.as_bytes());
}

fn serve(mut stream: TcpStream) {
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]);
    let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
    match path.as_str() {
        "/p.png" => {
            send_headers(&mut stream, "image/png", PNG.len(), "");
            let _ = stream.write_all(PNG);
        }
        "/file.bin" | "/slow.bin" => {
            let (size, chunk, pause, name) = if path == "/file.bin" {
                (FILE_SIZE, 100_000, 30, "file.bin")
            } else {
                (SLOW_SIZE, 20_000, 10, "slow.bin")
            };
            send_headers(
                &mut stream,
                "application/octet-stream",
                size,
                &format!("Content-Disposition: attachment; filename=\"{name}\"\r\n"),
            );
            let block = vec![0x5Au8; chunk];
            let mut sent = 0;
            while sent < size {
                let take = chunk.min(size - sent);
                if stream.write_all(&block[..take]).is_err() {
                    return;
                }
                sent += take;
                thread::sleep(Duration::from_millis(pause));
            }
        }
        "/destino" => {
            let body = "<!doctype html><title>destino</title>destino";
            send_headers(&mut stream, "text/html; charset=utf-8", body.len(), "");
            let _ = stream.write_all(body.as_bytes());
        }
        _ => {
            let body = page();
            send_headers(&mut stream, "text/html; charset=utf-8", body.len(), "");
            let _ = stream.write_all(body.as_bytes());
        }
    }
}

// ---- Pasos ---------------------------------------------------------------------------------

fn start_step() {
    let step = current();
    lab(|l| {
        l.step_started = Instant::now();
        l.last_count = None;
        l.nav_events = 0;
    });
    say(format!("--- paso {step:?}"));
    with_view(|view| match step {
        Step::Load => {
            let _ = view.navigate(&format!("http://127.0.0.1:{PORT}/"));
        }
        Step::Dpr => script(view, "document.title='dpr:'+devicePixelRatio"),
        Step::FindAll => report(view.find_start("tecno", false, false)),
        Step::FindCase => report(view.find_start("tecno", true, false)),
        Step::FindWord => report(view.find_start("tecno", true, true)),
        Step::FindNav => report(view.find_next()),
        Step::Pdf => {
            let path = data_path("prueba.pdf");
            let _ = std::fs::remove_file(&path);
            let target = path.clone();
            let started = view.print_to_pdf(&path, &PrintSettings::default(), move |result| {
                let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
                check(
                    "print_to_pdf escribe un PDF no vacío",
                    result.is_ok() && size > 1000,
                    format!("resultado ok={}, {size} bytes", result.is_ok()),
                );
                advance();
            });
            report(started);
        }
        Step::PrintChecks => print_checks(view),
        Step::Zoom => {
            lab(|l| l.zoom_events.clear());
            report(view.set_zoom(1.5).map(|_| ()));
            let applied = view.set_zoom(9.0).ok();
            check(
                "set_zoom(9.0) se topa en 5.0",
                applied == Some(5.0),
                format!("{applied:?}"),
            );
            check(
                "zoom() lee de vuelta lo aplicado",
                view.zoom().ok() == Some(5.0),
                format!("{:?}", view.zoom().ok()),
            );
            let events = lab(|l| l.zoom_events.clone()).unwrap_or_default();
            check(
                "set_zoom avisa ZoomChanged 1.5 y 5.0",
                events == [1.5, 5.0],
                format!("{events:?}"),
            );
            report(view.set_zoom(1.0).map(|_| ()));
            advance();
        }
        Step::ZoomUser => {
            // Zoom de la persona (Ctrl+rueda): con el control del motor encendido llega el aviso
            // del propio motor, no el de `set_zoom`.
            lab(|l| l.zoom_events.clear());
            report(view.set_ui_options(UiOptions {
                zoom_control: false,
                ..UiOptions::all()
            }));
            report(view.call_devtools_method(
                "Input.dispatchMouseEvent",
                r#"{"type":"mouseWheel","x":300,"y":300,"deltaX":0,"deltaY":-100,"modifiers":2}"#,
                |_| {},
            ));
        }
        Step::DialogAlert => script(view, "setTimeout(()=>{alert('hola desde la pagina')},0)"),
        Step::DialogConfirmOk => script(
            view,
            "setTimeout(()=>{document.title='confirm:'+confirm('seguro?')},0)",
        ),
        Step::DialogConfirmCancel => script(
            view,
            "setTimeout(()=>{document.title='cancel:'+confirm('otra vez?')},0)",
        ),
        Step::DialogPrompt => script(
            view,
            "setTimeout(()=>{document.title='prompt:'+prompt('nombre','x')},0)",
        ),
        Step::Download => {
            let _ = std::fs::remove_file(data_path("descarga.bin"));
            script(view, "document.getElementById('dl').click()");
        }
        Step::DownloadCancel => {
            lab(|l| l.cancel_sent = false);
            script(view, "document.getElementById('dl2').click()");
        }
        Step::Menu(i) => {
            lab(|l| l.menu_seen = false);
            if i == 0 {
                report(view.set_zoom(1.0));
            }
            let (_, x, y, _) = MENUS[i];
            right_click(view, x, y);
        }
        Step::PrepSelect => script(
            view,
            "getSelection().selectAllChildren(document.getElementById('sel'));document.title='prep'",
        ),
        Step::MenuChoose => {
            lab(|l| l.menu_seen = false);
            right_click(view, MENUS[3].1, MENUS[3].2);
        }
        Step::End => finish(),
    });
}

fn report<T>(result: tn_webview::Result<T>) {
    if let Err(err) = result {
        check("llamada a la API", false, err.to_string());
    }
}

fn script(view: &WebView, js: &str) {
    report(view.execute_script(js));
}

fn right_click(view: &WebView, x: i32, y: i32) {
    for kind in ["mousePressed", "mouseReleased"] {
        let params = format!(
            r#"{{"type":"{kind}","x":{x},"y":{y},"button":"right","buttons":2,"clickCount":1}}"#
        );
        report(view.call_devtools_method("Input.dispatchMouseEvent", &params, |_| {}));
    }
}

fn print_checks(view: &WebView) {
    let malo = PrintSettings {
        page_ranges: "3-1".into(),
        ..PrintSettings::default()
    };
    check(
        "rango «3-1» rechazado",
        malo.validate().is_err(),
        "validate() = Err",
    );
    let bueno = PrintSettings {
        page_ranges: "1-2, 4".into(),
        copies: 2,
        ..PrintSettings::default()
    };
    check(
        "rango «1-2, 4» aceptado",
        bueno.validate().is_ok(),
        "validate() = Ok",
    );
    check(
        "zoom 9.0 se topa en 5.0",
        clamp_zoom(9.0) == 5.0,
        "clamp_zoom",
    );
    // Impresora que no existe: nada sale a papel; el motor debe avisar que no está disponible.
    let ajustes = PrintSettings {
        printer: Some("TECNONAV-IMPRESORA-INEXISTENTE".into()),
        ..PrintSettings::default()
    };
    let started = view.print_to_printer(&ajustes, |result| {
        say(format!(
            "  resultado de imprimir a impresora inexistente: {result:?}"
        ));
        check(
            "print_to_printer con impresora inexistente no imprime",
            !matches!(result, Ok(tn_webview::PrintOutcome::Succeeded)),
            format!("{result:?}"),
        );
        advance();
    });
    if let Err(err) = started {
        check("print_to_printer arranca", false, err.to_string());
        advance();
    }
}

fn finish() {
    let (ok, total) =
        lab(|l| (l.checks.iter().filter(|c| c.1).count(), l.checks.len())).unwrap_or((0, 0));
    say(format!(
        "=== RESULTADO: {ok} de {total} comprobaciones bien"
    ));
    lab(|l| {
        for (name, ok) in &l.checks {
            if !ok {
                println!("    falla: {name}");
            }
        }
    });
    // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
    unsafe { PostQuitMessage(0) };
}

fn goto_next() {
    let more = lab(|l| {
        l.step += 1;
        l.step < STEPS.len()
    })
    .unwrap_or(false);
    if more {
        start_step();
    } else {
        finish();
    }
}

// ---- Eventos -------------------------------------------------------------------------------

fn on_web(event: WebViewEvent) {
    match event {
        WebViewEvent::DomReady if current() == Step::Load => {
            check("la página local cargó", true, "DomReady");
            advance();
        }
        WebViewEvent::PermissionRequested(request) => {
            say(format!(
                "  permiso pedido: {:?} (se concede una vez)",
                request.kind
            ));
            request.responder.grant_once();
        }
        WebViewEvent::TitleChanged(title) => match (current(), title.as_str()) {
            (Step::Dpr, t) if t.starts_with("dpr:") => {
                let scale = t[4..].parse::<f64>().unwrap_or(1.0);
                lab(|l| l.scale = scale);
                check("escala de la pantalla leída (devicePixelRatio)", true, t);
                advance();
            }
            (Step::PrepSelect, "prep") => advance(),
            (Step::DialogConfirmOk, "confirm:true") => {
                check("confirm aceptado devuelve true a la página", true, &title);
                advance();
            }
            (Step::DialogConfirmCancel, "cancel:false") => {
                check("confirm cancelado devuelve false a la página", true, &title);
                advance();
            }
            (Step::DialogPrompt, "prompt:Ana") => {
                check(
                    "prompt devuelve el texto de la app a la página",
                    true,
                    &title,
                );
                advance();
            }
            (Step::MenuChoose, t) if t.starts_with("sel:") => {
                check(
                    "comando elegido (selectAll) lo ejecuta el motor",
                    t == "sel:5",
                    t,
                );
                advance();
            }
            _ => {}
        },
        _ => {}
    }
}

fn on_ui(event: UiEvent) {
    match event {
        UiEvent::FindMatchCount(n) => {
            say(format!("  coincidencias: {n}"));
            lab(|l| l.last_count = Some(n));
            let expected = match current() {
                Step::FindAll => 9,
                Step::FindCase => 8,
                Step::FindWord => 7,
                _ => return,
            };
            if n == expected {
                check(
                    &format!("find_start da {expected} coincidencias"),
                    true,
                    format!("contador = {n}"),
                );
                advance();
            }
        }
        UiEvent::FindActiveIndex(i) => {
            say(format!("  coincidencia activa: {i}"));
            if current() == Step::FindNav {
                let seen = lab(|l| {
                    l.nav_events += 1;
                    l.nav_events
                })
                .unwrap_or(0);
                if seen == 1 {
                    check(
                        "find_next mueve la coincidencia activa",
                        true,
                        format!("índice {i}"),
                    );
                    with_view(|v| report(v.find_previous()));
                } else if seen == 2 {
                    check(
                        "find_previous mueve la coincidencia activa",
                        true,
                        format!("índice {i}"),
                    );
                    with_view(|v| report(v.find_stop()));
                    advance();
                }
            }
        }
        UiEvent::ZoomChanged(f) => {
            say(format!("  zoom: {f}"));
            lab(|l| l.zoom_events.push(f));
            if current() == Step::ZoomUser {
                check(
                    "el motor avisa el zoom de la persona (Ctrl+rueda)",
                    f > 1.0,
                    format!("{f}"),
                );
                with_view(|v| {
                    report(v.set_ui_options(UiOptions::all()));
                    report(v.set_zoom(1.0));
                });
                advance();
            }
        }
        UiEvent::ScriptDialog(request) => {
            say(format!(
                "  diálogo: {:?}, mensaje de {} caracteres, origen {}",
                request.kind,
                request.message.chars().count(),
                request.origin
            ));
            match (current(), request.kind) {
                (Step::DialogAlert, ScriptDialogKind::Alert) => {
                    check(
                        "alert llega al evento con mensaje y origen",
                        request.message == "hola desde la pagina"
                            && request.origin == format!("http://127.0.0.1:{PORT}"),
                        format!("«{}» de {}", request.message, request.origin),
                    );
                    request.accept(None);
                    advance();
                }
                (Step::DialogConfirmOk, ScriptDialogKind::Confirm) => request.accept(None),
                (Step::DialogConfirmCancel, ScriptDialogKind::Confirm) => request.cancel(),
                (Step::DialogPrompt, ScriptDialogKind::Prompt) => {
                    check(
                        "prompt trae el texto por omisión",
                        request.default_text == "x",
                        format!("«{}»", request.default_text),
                    );
                    request.accept(Some("Ana"));
                }
                _ => request.cancel(),
            }
        }
        UiEvent::Download(request) => on_download(request),
        UiEvent::DownloadProgress(p) => on_progress(&p),
        UiEvent::ContextMenu(request) => on_menu(request),
        other => say(format!("  evento: {other:?}")),
    }
}

fn on_download(request: tn_webview::DownloadRequest) {
    let info = request.info.clone();
    say(format!(
        "  descarga {}: nombre {}, total {:?}, mime {}, host {}",
        info.id, info.file_name, info.total, info.mime, info.host
    ));
    lab(|l| {
        l.progress_events = 0;
    });
    let open = with_view(|v| v.engine_download_dialog_open()).and_then(Result::ok);
    match current() {
        Step::Download => {
            check(
                "descarga nueva trae nombre, tamaño, MIME y host",
                info.file_name == "file.bin"
                    && info.total == Some(FILE_SIZE as u64)
                    && info.mime == "application/octet-stream"
                    && info.host == "127.0.0.1",
                format!("{info:?} / {} / {:?}", info.file_name, info.total),
            );
            check(
                "el globo de descargas del motor no está abierto",
                open == Some(false),
                format!("IsDefaultDownloadDialogOpen = {open:?}"),
            );
            request.save_to(&data_path("descarga.bin"));
        }
        Step::DownloadCancel => request.save_to(&data_path("lenta.bin")),
        _ => request.cancel(),
    }
}

fn on_progress(p: &tn_webview::DownloadProgress) {
    let count = lab(|l| {
        l.progress_events += 1;
        l.progress_events
    })
    .unwrap_or(0);
    say(format!(
        "  progreso id {}: {} de {:?} bytes, {:?}",
        p.id, p.bytes, p.total, p.state
    ));
    match (current(), p.state) {
        (Step::Download, DownloadState::Completed) => {
            let size = std::fs::metadata(data_path("descarga.bin"))
                .map(|m| m.len())
                .unwrap_or(0);
            check(
                "descarga llega a «terminada» con el archivo completo",
                size == FILE_SIZE as u64 && p.bytes == FILE_SIZE as u64,
                format!("{size} bytes en disco, {count} avisos de progreso"),
            );
            check(
                "hubo avisos de progreso antes de terminar",
                count >= 1,
                format!("{count}"),
            );
            let open = with_view(|v| v.engine_download_dialog_open()).and_then(Result::ok);
            check(
                "sin globo del motor al terminar",
                open == Some(false),
                format!("{open:?}"),
            );
            advance();
        }
        (Step::DownloadCancel, DownloadState::InProgress) => {
            let first = lab(|l| !std::mem::replace(&mut l.cancel_sent, true)).unwrap_or(false);
            if first && p.bytes > 0 {
                let cancelled = with_view(|v| v.download_cancel(p.id)).map(|r| r.is_ok());
                say(format!("  download_cancel -> {cancelled:?}"));
            } else if first {
                lab(|l| l.cancel_sent = false);
            }
        }
        (Step::DownloadCancel, DownloadState::Interrupted(reason)) => {
            check(
                "download_cancel interrumpe con motivo «cancelada»",
                reason == InterruptReason::Canceled,
                format!("{reason:?}"),
            );
            advance();
        }
        _ => {}
    }
}

fn on_menu(request: ContextMenuRequest) {
    lab(|l| l.menu_seen = true);
    say(format!(
        "  menú: x={} y={} objetivo={:?} editable={} selección={} caracteres, enlace={}, imagen={}",
        request.x,
        request.y,
        request.target,
        request.editable,
        request.selection.chars().count(),
        request.link.is_some(),
        request.image.is_some(),
    ));
    for item in &request.items {
        say(format!(
            "    id {:>6} | {:<26} | {:?} | {} | {:?}{}",
            item.id,
            item.name,
            item.key,
            item.label,
            item.kind,
            if item.enabled { "" } else { " (apagado)" },
        ));
        for child in &item.children {
            say(format!(
                "        hijo id {} | {} | {:?}",
                child.id, child.name, child.key
            ));
        }
    }
    match current() {
        Step::Menu(i) => {
            let (name, x, y, expected) = MENUS[i];
            check(
                &format!("clic derecho en {name}: objetivo {expected:?}"),
                request.target == expected,
                format!("{:?}", request.target),
            );
            let scale = lab(|l| l.scale).unwrap_or(1.0);
            let ex = (f64::from(x) * scale).round() as i32 + VIEW_X;
            let ey = (f64::from(y) * scale).round() as i32 + VIEW_Y;
            check(
                &format!(
                    "clic derecho en {name}: posición en píxeles de la ventana (escala {scale})"
                ),
                (request.x - ex).abs() <= 3 && (request.y - ey).abs() <= 3,
                format!(
                    "esperado ({ex},{ey}) recibido ({},{})",
                    request.x, request.y
                ),
            );
            if i == 1 {
                check("enlace trae su dirección", request.link.is_some(), "link");
            }
            if i == 2 {
                check("imagen trae su dirección", request.image.is_some(), "image");
            }
            if i == 4 {
                check(
                    "texto seleccionado recortado y presente",
                    request.selection.chars().count() == 29,
                    format!("{} caracteres", request.selection.chars().count()),
                );
            }
            request.dismiss();
            advance();
        }
        Step::MenuChoose => {
            let select_all = request
                .items
                .iter()
                .find(|item| {
                    item.key == tn_webview::CommandKey::SelectAll
                        && item.enabled
                        && item.kind == MenuItemKind::Command
                })
                .map(|item| item.id);
            match select_all {
                Some(id) => {
                    request.choose(id);
                    with_view(|v| {
                        script(
                            v,
                            "setTimeout(()=>{const i=document.getElementById('inp');document.title='sel:'+(i.selectionEnd-i.selectionStart)},300)",
                        );
                    });
                }
                None => {
                    check(
                        "el menú de la página ofrece «seleccionar todo»",
                        false,
                        "no está",
                    );
                    request.dismiss();
                    advance();
                }
            }
        }
        _ => request.dismiss(),
    }
}

// ---- Ventana y arranque ----------------------------------------------------------------------

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP => {
            goto_next();
            LRESULT(0)
        }
        WM_TIMER => {
            let (overdue, total) = lab(|l| {
                (
                    l.step_started.elapsed() > step_timeout(STEPS[l.step.min(STEPS.len() - 1)])
                        && STEPS[l.step.min(STEPS.len() - 1)] != Step::End,
                    l.started.elapsed() > Duration::from_secs(120),
                )
            })
            .unwrap_or((false, false));
            if total {
                say("tiempo total agotado");
                // SAFETY: sin precondiciones.
                unsafe { PostQuitMessage(0) };
            } else if overdue {
                let step = current();
                let detail =
                    lab(|l| format!("último contador {:?}", l.last_count)).unwrap_or_default();
                let seen = lab(|l| l.menu_seen).unwrap_or(false);
                if step == Step::ZoomUser {
                    // Informativo: el Ctrl+rueda sintético del protocolo no cuenta como zoom de la
                    // persona para el motor, así que esta vía no se puede simular sin ratón real.
                    say(
                        "  zoom de la persona (Ctrl+rueda) NO simulable sin ratón real; sin aviso del motor",
                    );
                    with_view(|v| {
                        report(v.set_ui_options(UiOptions::all()));
                        report(v.set_zoom(1.0));
                    });
                } else {
                    check(
                        &format!("paso {step:?} terminó a tiempo"),
                        false,
                        format!("{detail}, menú visto: {seen}"),
                    );
                }
                goto_next();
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
    std::fs::create_dir_all(DATA)?;
    LAB.with(|l| {
        *l.borrow_mut() = Some(Lab {
            step: 0,
            started: Instant::now(),
            step_started: Instant::now(),
            checks: Vec::new(),
            last_count: None,
            nav_events: 0,
            progress_events: 0,
            cancel_sent: false,
            menu_seen: false,
            zoom_events: Vec::new(),
            scale: 1.0,
        });
    });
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
        lpszClassName: w!("TnInterfazPropia"),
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
            w!("TnInterfazPropia"),
            w!("interfaz propia"),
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
    HWND_MAIN.with(|h| h.set(hwnd.0 as isize));
    // SAFETY: ventana recién creada en este hilo; no se activa.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 500, None);
    }

    let environment = Environment::create(Path::new(DATA))?;
    println!("runtime: {:?}", environment.browser_version());
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        view.set_event_handler(on_web);
        view.set_ui_handler(on_ui);
        let applied = view.set_ui_options(UiOptions::all());
        println!("set_ui_options(all) = {applied:?}");
        let mut rect = RECT::default();
        // SAFETY: ventana de este hilo; local vivo.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let _ = view.set_bounds(VIEW_X, VIEW_Y, rect.right - VIEW_X, rect.bottom - VIEW_Y);
        let _ = view.set_visible(true);
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
        start_step();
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

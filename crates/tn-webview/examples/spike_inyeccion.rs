//! SPIKE S2 (prueba, no es parte del producto): ¿un guion registrado con
//! `AddScriptToExecuteOnDocumentCreated` justo al iniciar una navegación corre ANTES del primer
//! `<script>` de esa misma página, en el marco principal y en un iframe de otro origen?
//!
//! Estrategias (50 repeticiones cada una, intercaladas, en la MISMA vista):
//! - `N`: control, sin guion. Debe dar 0 % (valida que la prueba distingue).
//! - `A`: se registra en `NavigationStarting` (y `FrameNavigationStarting`) sin esperar.
//! - `B`: en `WebResourceRequested` del documento se toma `GetDeferral`, se registra y se
//!   completa el deferral cuando `AddScript` termina.
//! - `P`: referencia: se registra, se espera el completado y solo entonces se navega.
//!
//! El guion de cada navegación `n` pone `window.__tn=1; window.__tnn=n`; la página (servida por
//! un servidor HTTP mínimo con `std::net` en 127.0.0.1) lo lee en un `<script>` inline al inicio
//! del `<head>` y reporta por una petición de imagen. Así un guion viejo de otra navegación no
//! cuenta como acierto. El iframe va en otro puerto (otro origen). Las navegaciones alternan
//! `127.0.0.1` y `localhost` (cambio de sitio) en la misma vista.
//!
//! Ventana fuera de pantalla (x = -32000) y sin activar. Datos en `D:\TECNONAV-BUILD\spike\s2\datos`.
//! Uso: `cargo run -p tn-webview --example spike_inyeccion [repeticiones]`.

use std::{
    cell::RefCell,
    collections::HashMap,
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, CoTaskMemPWSTR,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, CreateCoreWebView2EnvironmentWithOptions,
        ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Deferral,
    },
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, MSG,
            PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow,
            TranslateMessage, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_OVERLAPPEDWINDOW,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

const PORT_A: u16 = 18_431; // página principal
const PORT_B: u16 = 18_432; // iframe (otro origen)
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\spike\s2\datos";

// ---------------------------------------------------------------- servidor

#[derive(Default)]
struct Srv {
    reports: Vec<Report>,
    arrivals: HashMap<u32, Instant>,
}

#[derive(Clone, Debug)]
struct Report {
    n: u32,
    frame: String,
    phase: String,
    tn: i64,
    nn: i64,
    nf: i64,
}

fn query_get(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| v.to_owned())
    })
}

/// JS de la sonda: lee las marcas y reporta por una imagen.
fn probe_js(n: u32, frame: &str, phase: &str, port: u16) -> String {
    format!(
        "(function(){{var q='n={n}&f={frame}&p={phase}&tn='+(window.__tn===1?1:0)\
         +'&nn='+(window.__tnn===undefined?-1:window.__tnn)\
         +'&nf='+(window.__tnf===undefined?-1:window.__tnf);\
         new Image().src='http://127.0.0.1:{port}/r?'+q+'&_='+Math.random();}})();"
    )
}

fn page_html(n: u32) -> String {
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>s2</title>\
<script>{head}</script></head><body>\
<iframe src=\"http://127.0.0.1:{PORT_B}/frame?n={n}\" width=300 height=100></iframe>\
<script>window.addEventListener('load',function(){{{load}}});</script>\
</body></html>",
        head = probe_js(n, "top", "h", PORT_A),
        load = probe_js(n, "top", "l", PORT_A),
    )
}

fn frame_html(n: u32) -> String {
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>f</title>\
<script>{head}</script></head><body>iframe\
<script>window.addEventListener('load',function(){{{load}}});</script>\
</body></html>",
        head = probe_js(n, "if", "h", PORT_B),
        load = probe_js(n, "if", "l", PORT_B),
    )
}

fn handle(mut stream: TcpStream, srv: &Arc<Mutex<Srv>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 8192];
    let mut len = 0;
    loop {
        match stream.read(&mut buf[len..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                len += read;
                if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") || len == buf.len() {
                    break;
                }
            }
        }
    }
    // Instante en que llegó la petición completa (no el de la conexión: Chromium abre
    // conexiones por adelantado).
    let arrived = Instant::now();
    let text = String::from_utf8_lossy(&buf[..len]);
    let target = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let n: u32 = query_get(query, "n")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let (status, ctype, body) = match path {
        "/page" => {
            if let Ok(mut s) = srv.lock() {
                s.arrivals.entry(n).or_insert(arrived);
            }
            ("200 OK", "text/html; charset=utf-8", page_html(n))
        }
        "/frame" => ("200 OK", "text/html; charset=utf-8", frame_html(n)),
        "/r" => {
            if let Ok(mut s) = srv.lock() {
                s.reports.push(Report {
                    n,
                    frame: query_get(query, "f").unwrap_or_default(),
                    phase: query_get(query, "p").unwrap_or_default(),
                    tn: query_get(query, "tn")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(-9),
                    nn: query_get(query, "nn")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(-9),
                    nf: query_get(query, "nf")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(-9),
                });
            }
            ("204 No Content", "text/plain", String::new())
        }
        _ => ("404 Not Found", "text/plain", String::new()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn serve(addr: &str, srv: Arc<Mutex<Srv>>) {
    let Ok(listener) = TcpListener::bind(addr) else {
        println!("aviso: no se pudo escuchar en {addr}");
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let srv = srv.clone();
            std::thread::spawn(move || handle(stream, &srv));
        }
    });
}

// ---------------------------------------------------------------- guía de la prueba

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Strat {
    N,
    A,
    B,
    P,
    C,
    D,
    F,
}

impl Strat {
    const ALL: [Strat; 7] = [
        Strat::N,
        Strat::A,
        Strat::B,
        Strat::P,
        Strat::C,
        Strat::D,
        Strat::F,
    ];
    fn letter(self) -> &'static str {
        match self {
            Strat::N => "N",
            Strat::A => "A",
            Strat::B => "B",
            Strat::P => "P",
            Strat::C => "C",
            Strat::D => "D",
            Strat::F => "F",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Strat::N => "N control",
            Strat::A => "A NavStarting",
            Strat::B => "B deferral",
            Strat::P => "P pre-espera",
            Strat::C => "C WRR sin deferral",
            Strat::D => "D WRR deferral tope 100ms",
            Strat::F => "F cancelar+registrar+renavegar",
        }
    }
}

struct Nav {
    n: u32,
    strat: Strat,
    cross_site: bool,
    t0: Instant,
    t_done: Option<Instant>,
    reg_call: Option<Instant>,
    reg_done: Option<Instant>,
    reg_failed: bool,
    frame_reg_done: bool,
}

struct Done {
    nav: Nav,
    top_h: Option<bool>,
    top_l: Option<bool>,
    if_h: Option<bool>,
    if_l: Option<bool>,
    if_frame_script: Option<bool>,
    pre_request: Option<bool>,
    nav_ms: Option<f64>,
    reg_ms: Option<f64>,
}

struct Driver {
    core: ICoreWebView2,
    srv: Arc<Mutex<Srv>>,
    plan: Vec<(Strat, bool, u32)>, // estrategia, cambio de sitio, n
    idx: usize,
    cur: Option<Nav>,
    ids: Vec<String>,
    done: Vec<Done>,
    warmup: bool,
}

/// Conductor compartido de la prueba.
type SharedDriver = Rc<RefCell<Driver>>;
/// Deferral retenido de una petición, que se suelta al completar o al vencer el tope.
type DeferralSlot = Rc<RefCell<Option<ICoreWebView2Deferral>>>;

thread_local! {
    static DRV: RefCell<Option<SharedDriver>> = const { RefCell::new(None) };
    static PENDING: RefCell<Vec<(Instant, u64, DeferralSlot)>> =
        const { RefCell::new(Vec::new()) };
    static KEEP: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}

fn max_ms() -> u64 {
    std::env::var("SPIKE_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8000)
}

fn verbose() -> bool {
    std::env::var_os("SPIKE_VERBOSE").is_some()
}

fn drv() -> Option<SharedDriver> {
    DRV.with(|d| d.borrow().clone())
}

fn read_pwstr(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut raw = PWSTR::null();
    if read(&mut raw).is_err() || raw.is_null() {
        return String::new();
    }
    CoTaskMemPWSTR::from(raw).to_string()
}

fn js_for_top(n: u32) -> String {
    format!("window.__tn=1;window.__tnn={n};")
}

fn js_for_frame(n: u32) -> String {
    format!("window.__tnf={n};")
}

/// Llama a AddScript; al terminar guarda el id y marca el instante. `after` corre al final.
fn add_script(
    core: &ICoreWebView2,
    js: &str,
    n: u32,
    frame: bool,
    after: impl FnOnce() + 'static,
) -> windows::core::Result<()> {
    let code = HSTRING::from(js);
    let core_for_remove = core.clone();
    let handler =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            let now = Instant::now();
            if let Some(d) = drv() {
                let mut d = d.borrow_mut();
                let stale = d.cur.as_ref().map(|c| c.n) != Some(n);
                if result.is_err() {
                    if let Some(c) = d.cur.as_mut() {
                        c.reg_failed = true;
                    }
                } else if stale {
                    // Terminó tarde: se retira ya para no contaminar la siguiente.
                    let hs = HSTRING::from(id.as_str());
                    // SAFETY: interfaz COM válida en su hilo; `hs` vive durante la llamada.
                    let _ = unsafe {
                        core_for_remove.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(hs.as_ptr()))
                    };
                } else {
                    d.ids.push(id);
                }
                if !stale && let Some(c) = d.cur.as_mut() {
                    if frame {
                        c.frame_reg_done = true;
                    } else {
                        c.reg_done = Some(now);
                    }
                }
            }
            after();
            Ok(())
        }));
    // SAFETY: `code` y el manejador viven durante la llamada; hilo de interfaz.
    unsafe { core.AddScriptToExecuteOnDocumentCreated(PCWSTR(code.as_ptr()), &handler) }
}

/// Cierra la navegación actual (si hay) y arranca la siguiente.
fn start_next() {
    let Some(d) = drv() else { return };
    let (core, url, strat, n) = {
        let mut d = d.borrow_mut();
        // Retira los guiones de la navegación anterior.
        let ids = std::mem::take(&mut d.ids);
        for id in ids {
            let hs = HSTRING::from(id.as_str());
            // SAFETY: interfaz COM válida en su hilo; `hs` vive durante la llamada.
            let _ = unsafe {
                d.core
                    .RemoveScriptToExecuteOnDocumentCreated(PCWSTR(hs.as_ptr()))
            };
        }
        if d.idx >= d.plan.len() {
            // SAFETY: sin precondiciones.
            unsafe { PostQuitMessage(0) };
            return;
        }
        let (strat, cross, n) = d.plan[d.idx];
        let host = if cross { "localhost" } else { "127.0.0.1" };
        let url = format!("http://{host}:{PORT_A}/page?n={n}");
        d.cur = Some(Nav {
            n,
            strat,
            cross_site: cross,
            t0: Instant::now(),
            t_done: None,
            reg_call: None,
            reg_done: None,
            reg_failed: false,
            frame_reg_done: false,
        });
        (d.core.clone(), url, strat, n)
    };
    let navigate = {
        let core = core.clone();
        let url = url.clone();
        move || {
            let hs = HSTRING::from(url.as_str());
            // SAFETY: interfaz COM válida en su hilo; `hs` vive durante la llamada.
            if let Err(e) = unsafe { core.Navigate(PCWSTR(hs.as_ptr())) } {
                println!("error Navigate: {e}");
            }
        }
    };
    if strat == Strat::P {
        if let Some(c) = d.borrow_mut().cur.as_mut() {
            c.reg_call = Some(Instant::now());
        }
        if add_script(&core, &js_for_top(n), n, false, navigate).is_err() {
            println!("error AddScript P");
        }
    } else {
        navigate();
    }
}

/// Completa los deferrals que superan su tope (D: 100 ms; B: 3 s para detectar bloqueo).
fn release_old_deferrals() {
    PENDING.with(|p| {
        p.borrow_mut().retain(|(since, cap, slot)| {
            if since.elapsed() >= Duration::from_millis(*cap) {
                if let Some(deferral) = slot.borrow_mut().take() {
                    // SAFETY: deferral válido, se completa una sola vez, en su hilo.
                    let _ = unsafe { deferral.Complete() };
                }
                false
            } else {
                slot.borrow().is_some()
            }
        });
    });
}

fn finalize_if_ready() {
    release_old_deferrals();
    let Some(d) = drv() else { return };
    let mut d = d.borrow_mut();
    let Some(cur) = d.cur.as_ref() else { return };
    let elapsed_total = cur.t0.elapsed();
    let n = cur.n;
    let (top_h, top_l, if_h, if_l) = {
        let s = d.srv.lock().map(|s| s.reports.clone()).unwrap_or_default();
        let find = |f: &str, p: &str| {
            s.iter()
                .find(|r| r.n == n && r.frame == f && r.phase == p)
                .cloned()
        };
        (
            find("top", "h"),
            find("top", "l"),
            find("if", "h"),
            find("if", "l"),
        )
    };
    let all_in = top_h.is_some() && top_l.is_some() && if_h.is_some() && if_l.is_some();
    let nav_done_wait = cur.t_done.map(|t| t.elapsed()).unwrap_or_default();
    // Listo: todo reportado, o 1,5 s tras NavigationCompleted, o 8 s en total.
    let ready = all_in
        || (cur.t_done.is_some() && nav_done_wait > Duration::from_millis(1500))
        || elapsed_total > Duration::from_millis(max_ms());
    if !ready {
        return;
    }
    let nav = d.cur.take().expect("hay navegación");
    if verbose() {
        println!(
            "  [fin n={n} {:?}] top_h={:?} if_h={:?} reg_done={} t_done={}",
            nav.strat,
            top_h.as_ref().map(|r| (r.tn, r.nn)),
            if_h.as_ref().map(|r| (r.tn, r.nn)),
            nav.reg_done.is_some(),
            nav.t_done.is_some()
        );
    }
    let ok = |r: &Option<Report>| r.as_ref().map(|r| r.tn == 1 && r.nn == i64::from(n));
    let arrival = d.srv.lock().ok().and_then(|s| s.arrivals.get(&n).copied());
    let pre_request = match (nav.reg_done, arrival) {
        (Some(r), Some(a)) => Some(r <= a),
        _ => None,
    };
    let nav_ms = nav
        .t_done
        .map(|t| t.saturating_duration_since(nav.t0).as_secs_f64() * 1000.0);
    let reg_ms = match (nav.reg_call, nav.reg_done) {
        (Some(c), Some(r)) => Some(r.saturating_duration_since(c).as_secs_f64() * 1000.0),
        _ => None,
    };
    let result = Done {
        top_h: ok(&top_h),
        top_l: ok(&top_l),
        if_h: ok(&if_h),
        if_l: ok(&if_l),
        if_frame_script: if_h.as_ref().map(|r| r.nf == i64::from(n)),
        pre_request,
        nav_ms,
        reg_ms,
        nav,
    };
    if d.warmup {
        d.warmup = false;
    } else {
        d.done.push(result);
    }
    d.idx += 1;
    drop(d);
    start_next();
}

// ---------------------------------------------------------------- eventos de la vista

fn wire_events(core: &ICoreWebView2) -> windows::core::Result<()> {
    let mut token = 0i64;

    // A: NavigationStarting (marco principal).
    let handler = NavigationStartingEventHandler::create(Box::new(move |sender, args| {
        let (Some(core), Some(args)) = (sender, args) else {
            return Ok(());
        };
        // SAFETY: `args` válido en su hilo; `read_pwstr` libera el resultado.
        let uri = read_pwstr(|out| unsafe { args.Uri(out) });
        let Some(d) = drv() else { return Ok(()) };
        let todo = {
            let mut d = d.borrow_mut();
            match d.cur.as_mut() {
                Some(c)
                    if matches!(c.strat, Strat::A | Strat::F)
                        && uri.contains("/page?")
                        && c.reg_call.is_none() =>
                {
                    c.reg_call = Some(Instant::now());
                    Some((c.n, c.strat))
                }
                _ => None,
            }
        };
        if let Some((n, strat)) = todo {
            if strat == Strat::F {
                // Cancela esta navegación, registra y vuelve a navegar a la misma dirección.
                // SAFETY: `args` válido en su hilo.
                let _ = unsafe { args.SetCancel(true) };
                let again = core.clone();
                let _ = add_script(&core, &js_for_top(n), n, false, move || {
                    let hs = HSTRING::from(uri.as_str());
                    // SAFETY: interfaz COM válida en su hilo; `hs` vive durante la llamada.
                    let _ = unsafe { again.Navigate(PCWSTR(hs.as_ptr())) };
                });
            } else {
                let _ = add_script(&core, &js_for_top(n), n, false, || {});
            }
        }
        Ok(())
    }));
    // SAFETY: interfaz COM y manejador válidos; el token no se usa.
    unsafe { core.add_NavigationStarting(&handler, &mut token) }?;

    // A: FrameNavigationStarting (iframes).
    let handler = NavigationStartingEventHandler::create(Box::new(move |sender, args| {
        let (Some(core), Some(args)) = (sender, args) else {
            return Ok(());
        };
        // SAFETY: `args` válido en su hilo.
        let uri = read_pwstr(|out| unsafe { args.Uri(out) });
        let Some(d) = drv() else { return Ok(()) };
        let todo = {
            let d = d.borrow();
            match d.cur.as_ref() {
                Some(c) if c.strat == Strat::A && uri.contains("/frame?") => Some(c.n),
                _ => None,
            }
        };
        if let Some(n) = todo {
            let _ = add_script(&core, &js_for_frame(n), n, true, || {});
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_FrameNavigationStarting(&handler, &mut token) }?;

    // B: WebResourceRequested del documento con deferral.
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
        let (Some(core), Some(args)) = (sender, args) else {
            return Ok(());
        };
        // SAFETY: `args` válido en su hilo.
        let request = unsafe { args.Request() }?;
        // SAFETY: `request` válido en su hilo.
        let uri = read_pwstr(|out| unsafe { request.Uri(out) });
        if verbose() {
            println!("  [WRR] {uri}");
        }
        let Some(d) = drv() else { return Ok(()) };
        let todo = {
            let mut d = d.borrow_mut();
            match d.cur.as_mut() {
                Some(c)
                    if matches!(c.strat, Strat::B | Strat::C | Strat::D)
                        && uri.contains("/page?")
                        && c.reg_call.is_none() =>
                {
                    c.reg_call = Some(Instant::now());
                    Some(c.n)
                }
                _ => None,
            }
        };
        if let Some(n) = todo {
            let strat = d.borrow().cur.as_ref().map(|c| c.strat);
            let slot: DeferralSlot = Rc::new(RefCell::new(None));
            if strat != Some(Strat::C) {
                // SAFETY: `args` válido en su hilo.
                *slot.borrow_mut() = Some(unsafe { args.GetDeferral() }?);
                // D: tope de 100 ms. B: tope de 3 s, solo para detectar el bloqueo y que la
                // vista se recupere (sin tope, la navegación no avanza nunca).
                let cap = if strat == Some(Strat::D) { 100 } else { 3000 };
                PENDING.with(|p| p.borrow_mut().push((Instant::now(), cap, slot.clone())));
            }
            let result = add_script(&core, &js_for_top(n), n, false, move || {
                if let Some(deferral) = slot.borrow_mut().take() {
                    // SAFETY: el deferral es válido y se completa una sola vez, en su hilo.
                    let _ = unsafe { deferral.Complete() };
                }
            });
            if let Err(e) = result {
                println!("error AddScript B: {e}");
            }
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_WebResourceRequested(&handler, &mut token) }?;
    // SAFETY: patrón literal estático; hilo de interfaz.
    unsafe {
        core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT)
    }?;

    let handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        let mut ok = windows::core::BOOL(1);
        let mut status = Default::default();
        if let Some(args) = args {
            // SAFETY: `args` válido en su hilo; punteros a locales vivos.
            unsafe {
                let _ = args.IsSuccess(&mut ok);
                let _ = args.WebErrorStatus(&mut status);
            }
        }
        if verbose() {
            println!("  [NavCompleted] ok={} status={}", ok.as_bool(), status.0);
        }
        // Una navegación cancelada (estrategia F) no cuenta como terminada.
        if ok.as_bool()
            && let Some(d) = drv()
            && let Some(c) = d.borrow_mut().cur.as_mut()
            && c.t_done.is_none()
        {
            c.t_done = Some(Instant::now());
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_NavigationCompleted(&handler, &mut token) }?;
    Ok(())
}

// ---------------------------------------------------------------- ventana

fn fit(hwnd: HWND) {
    let mut rect = RECT::default();
    // SAFETY: `hwnd` es la ventana de este hilo y `rect` es un local vivo.
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    KEEP.with(|k| {
        if let Some(c) = k.borrow().as_ref() {
            // SAFETY: controlador válido en su hilo.
            let _ = unsafe { c.SetBounds(rect) };
        }
    });
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            finalize_if_ready();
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

// ---------------------------------------------------------------- informe

fn pct(v: &[Option<bool>]) -> String {
    let yes = v.iter().filter(|x| **x == Some(true)).count();
    let none = v.iter().filter(|x| x.is_none()).count();
    let tot = v.len();
    if none > 0 {
        format!("{yes}/{tot} (sin reporte {none})")
    } else {
        format!("{yes}/{tot}")
    }
}

fn stats(mut v: Vec<f64>) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    format!(
        "media {mean:.1} p50 {:.1} p95 {:.1} max {:.1}",
        p(0.5),
        p(0.95),
        v[v.len() - 1]
    )
}

fn report(done: &[Done]) {
    println!("\n===== RESULTADOS ({} navegaciones) =====", done.len());
    for strat in Strat::ALL {
        if !done.iter().any(|d| d.nav.strat == strat) {
            continue;
        }
        let rows: Vec<&Done> = done.iter().filter(|d| d.nav.strat == strat).collect();
        let col = |f: fn(&Done) -> Option<bool>| rows.iter().map(|d| f(d)).collect::<Vec<_>>();
        println!("\n-- {} ({} navegaciones)", strat.name(), rows.len());
        println!(
            "  marco principal, sonda en <head>: {}",
            pct(&col(|d| d.top_h))
        );
        println!(
            "  iframe otro origen, sonda <head>: {}",
            pct(&col(|d| d.if_h))
        );
        println!(
            "  principal en evento load:         {}",
            pct(&col(|d| d.top_l))
        );
        println!(
            "  iframe en evento load:            {}",
            pct(&col(|d| d.if_l))
        );
        if strat == Strat::A {
            println!(
                "  iframe con guion de FrameNavStarting: {}",
                pct(&col(|d| d.if_frame_script))
            );
        }
        for cross in [false, true] {
            let sub: Vec<Option<bool>> = rows
                .iter()
                .filter(|d| d.nav.cross_site == cross)
                .map(|d| d.top_h)
                .collect();
            println!(
                "  principal <head> {}: {}",
                if cross {
                    "cambio de sitio"
                } else {
                    "mismo sitio    "
                },
                pct(&sub)
            );
        }
        println!(
            "  AddScript registrado antes de que el servidor reciba la petición: {}",
            pct(&rows.iter().map(|d| d.pre_request).collect::<Vec<_>>())
        );
        println!(
            "  fallos AddScript: {}",
            rows.iter().filter(|d| d.nav.reg_failed).count()
        );
        println!(
            "  latencia AddScript (llamada->completado) ms: {}",
            stats(rows.iter().filter_map(|d| d.reg_ms).collect())
        );
        println!(
            "  navegación (inicio->NavigationCompleted) ms: {}",
            stats(rows.iter().filter_map(|d| d.nav_ms).collect())
        );
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let reps: u32 = std::env::args()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    tn_webview::init_com()?;
    std::fs::create_dir_all(DATA_DIR)?;

    let srv = Arc::new(Mutex::new(Srv::default()));
    for port in [PORT_A, PORT_B] {
        serve(&format!("127.0.0.1:{port}"), srv.clone());
        serve(&format!("[::1]:{port}"), srv.clone());
    }

    // SAFETY: sin precondiciones.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnSpikeInyeccion"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estáticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase".into());
    }
    // SAFETY: la clase está registrada; fuera de pantalla, sin activar, sin botón en la barra.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("TnSpikeInyeccion"),
            w!("spike inyeccion"),
            WS_OVERLAPPEDWINDOW,
            -32000,
            -32000,
            1000,
            700,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: `hwnd` es la ventana recién creada; no le quita el foco a nadie.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    // Plan: calentamiento + `reps` rondas; en cada ronda se rota el orden de estrategias y
    // se alterna el sitio (127.0.0.1 / localhost).
    let only = std::env::var("SPIKE_ONLY").unwrap_or_default();
    let active: Vec<Strat> = Strat::ALL
        .iter()
        .copied()
        .filter(|s| only.is_empty() || only.contains(s.letter()))
        .collect();
    let mut plan = vec![(Strat::N, false, 1u32)];
    let mut n = 2u32;
    for rep in 0..reps {
        let cross = rep % 2 == 1;
        for k in 0..active.len() {
            plan.push((active[(k + rep as usize) % active.len()], cross, n));
            n += 1;
        }
    }

    let folder = HSTRING::from(Path::new(DATA_DIR).as_os_str());
    let plan_cell = Rc::new(RefCell::new(Some(plan)));
    let srv2 = srv.clone();
    let env_handler =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, env| {
            code?;
            let env = env
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
            let plan_cell = plan_cell.clone();
            let srv2 = srv2.clone();
            let env_for_ver = env.clone();
            let ctl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |code, controller| {
                    code?;
                    let controller = controller.ok_or_else(|| {
                        windows::core::Error::from(windows::Win32::Foundation::E_POINTER)
                    })?;
                    // SAFETY: controlador recién creado en este hilo.
                    let core = unsafe { controller.CoreWebView2() }?;
                    // SAFETY: igual.
                    unsafe { controller.SetIsVisible(true) }?;
                    // SAFETY: entorno válido en su hilo; versión del motor para el informe.
                    let ver = read_pwstr(|out| unsafe { env_for_ver.BrowserVersionString(out) });
                    println!("runtime: {ver}");
                    KEEP.with(|k| *k.borrow_mut() = Some(controller));
                    fit(hwnd);
                    let plan = plan_cell.borrow_mut().take().unwrap_or_default();
                    println!("plan: {} navegaciones", plan.len());
                    wire_events(&core)?;
                    DRV.with(|d| {
                        *d.borrow_mut() = Some(Rc::new(RefCell::new(Driver {
                            core,
                            srv: srv2.clone(),
                            plan,
                            idx: 0,
                            cur: None,
                            ids: Vec::new(),
                            done: Vec::new(),
                            warmup: true,
                        })));
                    });
                    // Temporizador solo de la prueba: revisa si la navegación ya reportó.
                    // SAFETY: `hwnd` es la ventana de este hilo.
                    unsafe { SetTimer(Some(hwnd), 1, 10, None) };
                    start_next();
                    Ok(())
                },
            ));
            // SAFETY: `hwnd` es una ventana válida; el manejador vive hasta su invocación.
            unsafe { env.CreateCoreWebView2Controller(hwnd, &ctl_handler) }?;
            Ok(())
        }));
    // SAFETY: `folder` vive durante la llamada; el manejador hasta su invocación.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, None, &env_handler)
    }?;

    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estándar en el hilo que creó la ventana.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` fue llenado por `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if let Some(d) = drv() {
        report(&d.borrow().done);
    }
    // Cierra la vista antes que el entorno y suelta todo.
    KEEP.with(|k| {
        if let Some(c) = k.borrow_mut().take() {
            // SAFETY: controlador válido en su hilo.
            let _ = unsafe { c.Close() };
        }
    });
    DRV.with(|d| *d.borrow_mut() = None);
    Ok(())
}
